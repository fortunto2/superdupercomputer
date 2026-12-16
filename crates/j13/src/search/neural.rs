//! f32 CPU inference. Linear maps store input-major weights so each AXPY
//! across output channels can be vectorized without reassociating reductions.
use super::proposal::{Pairs, Proposal};
use crate::domain::hypergraph::{Hypergraph, Triple, N};
use std::collections::HashMap;

/// One tensor of an exported checkpoint (export_weights.py), little-endian f32.
pub(crate) struct Tensor {
    pub shape: Vec<usize>,
    pub data: Vec<f32>,
}
pub(crate) type Weights = HashMap<String, Tensor>;

#[derive(Clone)]
struct Linear {
    input: usize,
    output: usize,
    w: Vec<f32>,
    b: Vec<f32>,
}
impl Linear {
    fn load(weights: &mut Weights, name: &str, input: usize) -> Result<Self, String> {
        let w = weights
            .remove(&format!("{name}.weight"))
            .ok_or(format!("missing {name}.weight"))?;
        let b = weights
            .remove(&format!("{name}.bias"))
            .ok_or(format!("missing {name}.bias"))?;
        let output = b.data.len();
        if output == 0
            || b.shape != [output]
            || !(w.shape == [output, input] || w.shape == [output, input, 1, 1])
        {
            return Err(format!("invalid {name} dimensions"));
        }
        let mut t = vec![0.; w.data.len()];
        for i in 0..input {
            for j in 0..output {
                t[i * output + j] = w.data[j * input + i];
            }
        }
        Ok(Self {
            input,
            output,
            w: t,
            b: b.data,
        })
    }
    fn add(&self, x: &[f32], start: usize, y: &mut [f32]) {
        for (&v, row) in x
            .iter()
            .zip(self.w[start * self.output..].chunks_exact(self.output))
        {
            for (o, &w) in y.iter_mut().zip(row) {
                *o += v * w
            }
        }
    }
    fn run(&self, x: &[f32], y: &mut [f32]) {
        debug_assert_eq!(x.len(), self.input);
        y.copy_from_slice(&self.b);
        self.add(x, 0, y);
    }
}
#[derive(Clone)]
struct Norm {
    w: Vec<f32>,
    b: Vec<f32>,
}
impl Norm {
    fn load(weights: &mut Weights, name: &str, d: usize) -> Result<Self, String> {
        let mut take = |suffix| -> Result<Vec<f32>, String> {
            let t = weights
                .remove(&format!("{name}.{suffix}"))
                .ok_or(format!("missing {name}.{suffix}"))?;
            if t.shape != [d] {
                return Err(format!("invalid {name}"));
            }
            Ok(t.data)
        };
        Ok(Self {
            w: take("weight")?,
            b: take("bias")?,
        })
    }
    fn run(&self, x: &[f32], y: &mut [f32]) {
        let mean = x.iter().sum::<f32>() / x.len() as f32;
        let var = x.iter().map(|v| (v - mean) * (v - mean)).sum::<f32>() / x.len() as f32;
        let inv = (var + 1e-5).sqrt().recip();
        for i in 0..x.len() {
            y[i] = (x[i] - mean) * inv * self.w[i] + self.b[i]
        }
    }
}
fn gelu(x: f32) -> f32 {
    // A&S 7.1.26, max absolute erf error 1.5e-7. Torch uses erf GELU.
    let z = x * std::f32::consts::FRAC_1_SQRT_2;
    let t = 1. / (1. + 0.3275911 * z.abs());
    let poly =
        (((((1.0614054 * t - 1.4531521) * t) + 1.4214138) * t - 0.28449672) * t + 0.2548296) * t;
    0.5 * x * (1. + (1. - poly * (-z * z).exp()).copysign(z))
}
fn node(g: &Hypergraph, v: usize, m: usize, cond: f32) -> [f32; 10] {
    let mut x = [0.; 10];
    x[g.degree[v] as usize] = 1.;
    x[5] = f32::from(v < g.n);
    x[6] = g.n as f32 / N as f32;
    x[7] = m as f32 / N as f32;
    x[8] = (m as f32 - g.edges.len() as f32) / m.max(1) as f32;
    x[9] = cond / 2.;
    x
}
fn pair(code: usize) -> [f32; 4] {
    if code == 16 {
        [0., 0., 0., 1.]
    } else {
        [
            (code / 8) as f32,
            ((code / 2) % 4) as f32 / 3.,
            (code % 2) as f32,
            0.,
        ]
    }
}
#[derive(Clone)]
struct Layer {
    qkv: Linear,
    bias: Vec<f32>,
    o: Linear,
    n1: Norm,
    n2: Norm,
    ff1: Linear,
    ff2: Linear,
    heads: usize,
}
#[derive(Clone)]
pub struct EqNet {
    inp: Linear,
    pe: Vec<f32>,
    dp: usize,
    layers: Vec<Layer>,
    norm: Norm,
    s: Linear,
    u: Linear,
    q: Linear,
    g1: Linear,
    g2: Linear,
    h: Vec<f32>,
    qkv: Vec<f32>,
    att: Vec<f32>,
    tmp: Vec<f32>,
    hidden: Vec<f32>,
    us: Vec<f32>,
    qs: Vec<f32>,
    pair_in: Vec<f32>,
    pair_h: Vec<f32>,
}
impl EqNet {
    pub(crate) fn load(weights: &mut Weights) -> Result<Self, String> {
        let inp = Linear::load(weights, "inp", 10)?;
        let d = inp.output;
        let pin1 = Linear::load(weights, "pin.0", 4)?;
        let pin2 = Linear::load(weights, "pin.2", pin1.output)?;
        let dp = pin2.output;
        let mut pe = vec![0.; 17 * dp];
        let mut buf = vec![0.; pin1.output];
        for code in 0..17 {
            pin1.run(&pair(code), &mut buf);
            buf.iter_mut().for_each(|v| *v = gelu(*v));
            pin2.run(&buf, &mut pe[code * dp..(code + 1) * dp]);
        }
        let mut layers = Vec::new();
        while weights.contains_key(&format!("layers.{}.qkv.weight", layers.len())) {
            let prefix = format!("layers.{}", layers.len());
            let name = |k: &str| format!("{prefix}.{k}");
            let bias_map = Linear::load(weights, &name("bias"), dp)?;
            let heads = bias_map.output;
            let mut bias = vec![0.; 17 * heads];
            for (x, y) in pe.chunks_exact(dp).zip(bias.chunks_exact_mut(heads)) {
                bias_map.run(x, y)
            }
            let qkv = Linear::load(weights, &name("qkv"), d)?;
            let o = Linear::load(weights, &name("o"), d)?;
            let ff1 = Linear::load(weights, &name("ff.0"), d)?;
            let ff2 = Linear::load(weights, &name("ff.2"), ff1.output)?;
            if !d.is_multiple_of(heads)
                || qkv.output != 3 * d
                || o.output != d
                || ff1.output != 2 * d
                || ff2.output != d
            {
                return Err("invalid EqNet layer".into());
            }
            layers.push(Layer {
                qkv,
                bias,
                o,
                n1: Norm::load(weights, &name("n1"), d)?,
                n2: Norm::load(weights, &name("n2"), d)?,
                ff1,
                ff2,
                heads,
            });
        }
        let norm = Norm::load(weights, "norm", d)?;
        let s = Linear::load(weights, "s", d)?;
        let u = Linear::load(weights, "u", d)?;
        let q = Linear::load(weights, "q", d)?;
        let g1 = Linear::load(weights, "g.0", 2 * u.output + dp)?;
        let g2 = Linear::load(weights, "g.2", g1.output)?;
        if s.output != 1 || g2.output != 1 {
            return Err("invalid EqNet head".into());
        }
        Ok(Self {
            us: vec![0.; u.output * N],
            qs: vec![0.; q.output * N],
            pair_in: vec![0.; g1.input],
            pair_h: vec![0.; g1.output],
            inp,
            pe,
            dp,
            layers,
            norm,
            s,
            u,
            q,
            g1,
            g2,
            h: vec![0.; N * d],
            qkv: vec![0.; 3 * N * d],
            att: vec![0.; d],
            tmp: vec![0.; d],
            hidden: vec![0.; 2 * d],
        })
    }
}
impl Proposal for EqNet {
    fn logits(&mut self, g: &Hypergraph, m: usize, cond: f32, choices: &[Triple], out: &mut [f32]) {
        let n = g.n;
        let d = self.inp.output;
        // Padding is masked as attention keys. Only valid queries contribute to legal logits.
        let features = Pairs::of(g);
        let mut code = [[0; N]; N];
        for (i, row) in code.iter_mut().take(n).enumerate() {
            for (j, x) in row.iter_mut().take(n).enumerate() {
                *x = features.code(g, i, j)
            }
            self.inp
                .run(&node(g, i, m, cond), &mut self.h[i * d..(i + 1) * d]);
        }
        for l in &self.layers {
            for (x, qkv) in self
                .h
                .chunks_exact(d)
                .zip(self.qkv.chunks_exact_mut(3 * d))
                .take(n)
            {
                l.n1.run(x, &mut self.tmp);
                l.qkv.run(&self.tmp, qkv);
            }
            let hd = d / l.heads;
            let scale = (hd as f32).sqrt().recip();
            for (i, row) in code.iter().enumerate().take(n) {
                self.att.fill(0.);
                for head in 0..l.heads {
                    let offset = head * hd;
                    let query = &self.qkv[i * 3 * d + offset..][..hd];
                    let mut scores = [0.; N];
                    for (j, &code) in row.iter().take(n).enumerate() {
                        let key = &self.qkv[j * 3 * d + d + offset..][..hd];
                        scores[j] = query.iter().zip(key).map(|(a, b)| a * b).sum::<f32>() * scale
                            + l.bias[code * l.heads + head];
                    }
                    let max = scores[..n]
                        .iter()
                        .copied()
                        .fold(f32::NEG_INFINITY, f32::max);
                    let mut sum = 0.;
                    for a in &mut scores[..n] {
                        *a = (*a - max).exp();
                        sum += *a
                    }
                    for (j, &a) in scores.iter().enumerate().take(n) {
                        let val = &self.qkv[j * 3 * d + 2 * d + offset..][..hd];
                        for (o, &v) in self.att[offset..][..hd].iter_mut().zip(val) {
                            *o += a / sum * v;
                        }
                    }
                }
                let h = &mut self.h[i * d..][..d];
                l.o.run(&self.att, &mut self.tmp);
                for (v, r) in h.iter_mut().zip(&self.tmp) {
                    *v += r
                }
                l.n2.run(h, &mut self.tmp);
                l.ff1.run(&self.tmp, &mut self.hidden);
                self.hidden.iter_mut().for_each(|v| *v = gelu(*v));
                l.ff2.run(&self.hidden, &mut self.tmp);
                for (v, r) in h.iter_mut().zip(&self.tmp) {
                    *v += r
                }
            }
        }
        let mut single = [0.; N];
        let du = self.u.output;
        let rank = self.q.output;
        for i in 0..n {
            self.norm.run(&self.h[i * d..][..d], &mut self.tmp);
            self.s.run(&self.tmp, &mut single[i..=i]);
            self.u.run(&self.tmp, &mut self.us[i * du..][..du]);
            self.q.run(&self.tmp, &mut self.qs[i * rank..][..rank]);
        }
        let mut pairs = [[0.; N]; N];
        for a in 0..n {
            for b in a + 1..n {
                if g.degree[a] >= 4 || g.degree[b] >= 4 || g.adj[a] & (1 << b) != 0 {
                    continue;
                }
                for j in 0..du {
                    let (x, y) = (self.us[a * du + j], self.us[b * du + j]);
                    self.pair_in[j] = x + y;
                    self.pair_in[du + j] = x * y;
                }
                let pc = code[a][b] * self.dp;
                self.pair_in[2 * du..].copy_from_slice(&self.pe[pc..][..self.dp]);
                self.g1.run(&self.pair_in, &mut self.pair_h);
                self.pair_h.iter_mut().for_each(|v| *v = gelu(*v));
                self.g2.run(&self.pair_h, &mut pairs[a][b..=b]);
            }
        }
        for (&e, y) in choices.iter().zip(out) {
            if !g.masked_in(e) {
                *y = -1e9;
                continue;
            }
            let [a, b, c] = e;
            let cube = (0..rank)
                .map(|j| self.qs[a * rank + j] * self.qs[b * rank + j] * self.qs[c * rank + j])
                .sum::<f32>();
            *y = single[a] + single[b] + single[c] + pairs[a][b] + pairs[a][c] + pairs[b][c] + cube;
        }
    }
}

#[derive(Clone)]
pub struct PairNet {
    convs: Vec<Linear>,
    out: Linear,
    x: Vec<f32>,
    next: Vec<f32>,
    row: Vec<f32>,
    col: Vec<f32>,
    row_term: Vec<f32>,
    col_term: Vec<f32>,
}
impl PairNet {
    pub(crate) fn load(weights: &mut Weights) -> Result<Self, String> {
        let mut convs = Vec::new();
        let mut width = 24;
        let mut largest = width;
        while weights.contains_key(&format!("core.convs.{}.weight", convs.len())) {
            let conv = Linear::load(weights, &format!("core.convs.{}", convs.len()), 3 * width)?;
            width = conv.output;
            largest = largest.max(width);
            convs.push(conv);
        }
        let out = Linear::load(weights, "core.out", width)?;
        if out.output != 1 {
            return Err("invalid PairNet output".into());
        }
        Ok(Self {
            convs,
            out,
            x: vec![0.; N * N * largest],
            next: vec![0.; N * N * largest],
            row: vec![0.; N * largest],
            col: vec![0.; N * largest],
            row_term: vec![0.; N * largest],
            col_term: vec![0.; N * largest],
        })
    }
}
impl Proposal for PairNet {
    fn logits(&mut self, g: &Hypergraph, m: usize, cond: f32, choices: &[Triple], out: &mut [f32]) {
        let nodes: [_; N] = std::array::from_fn(|i| node(g, i, m, cond));
        let features = Pairs::of(g);
        let mut w = 24;
        // The reference averages over all N slots, including padding.
        for a in 0..N {
            for b in 0..N {
                let cell = &mut self.x[(a * N + b) * w..][..w];
                cell[..4].copy_from_slice(&pair(features.code(g, a, b)));
                cell[4..14].copy_from_slice(&nodes[a]);
                cell[14..].copy_from_slice(&nodes[b]);
            }
        }
        for conv in &self.convs {
            self.row[..N * w].fill(0.);
            self.col[..N * w].fill(0.);
            for a in 0..N {
                for b in 0..N {
                    let cell = &self.x[(a * N + b) * w..][..w];
                    for (j, &v) in cell.iter().enumerate() {
                        self.row[a * w + j] += v;
                        self.col[b * w + j] += v;
                    }
                }
            }
            let next = conv.output;
            self.row_term[..N * next].fill(0.);
            self.col_term[..N * next].fill(0.);
            // Factor the row/column terms of the concatenated 1x1 convolution.
            for i in 0..N {
                let r = &mut self.row[i * w..][..w];
                let c = &mut self.col[i * w..][..w];
                for v in r.iter_mut().chain(c.iter_mut()) {
                    *v /= N as f32;
                }
                conv.add(r, w, &mut self.row_term[i * next..][..next]);
                conv.add(c, 2 * w, &mut self.col_term[i * next..][..next]);
            }
            for a in 0..N {
                for b in 0..N {
                    let output = &mut self.next[(a * N + b) * next..][..next];
                    output.copy_from_slice(&conv.b);
                    conv.add(&self.x[(a * N + b) * w..][..w], 0, output);
                    for (j, v) in output.iter_mut().enumerate() {
                        *v = (*v + self.row_term[a * next + j] + self.col_term[b * next + j])
                            .max(0.);
                    }
                }
            }
            std::mem::swap(&mut self.x, &mut self.next);
            w = next;
        }
        let mut p = [[0.; N]; N];
        for (a, row) in p.iter_mut().enumerate().take(g.n) {
            for (b, v) in row.iter_mut().enumerate().take(g.n) {
                self.out
                    .run(&self.x[(a * N + b) * w..][..w], std::slice::from_mut(v));
            }
        }
        for (&e, y) in choices.iter().zip(out) {
            let [a, b, c] = e;
            *y = if g.masked_in(e) {
                p[a][a]
                    + p[b][b]
                    + p[c][c]
                    + (p[a][b] + p[b][a])
                    + (p[a][c] + p[c][a])
                    + (p[b][c] + p[c][b])
            } else {
                -1e9
            };
        }
    }
}
