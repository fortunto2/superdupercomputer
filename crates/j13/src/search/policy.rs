//! The NRPA policy (search/nrpa.rs): logit offsets W per labelled triple and F per feature code
//! on top of the swap table score / T, the recorded candidates of a rollout, and Rosin's adapt.
use crate::domain::hypergraph::{Triple, N};

/// Size of the feature code space: |inn & prev out| (4) x |inn & prev inn| (4) x sorted degree
/// triple of inn after the removal (64) x cover-share bucket (4).
pub const FEATURES: usize = 4 * 4 * 64 * 4;

/// Policy: labelled triple codes and invariant feature codes.
#[derive(Clone)]
pub struct Policy {
    pub w: Vec<f64>,
    pub feat: Vec<f64>,
}

/// One candidate swap of a step, as the policy sees it.
#[derive(Copy, Clone)]
pub struct Cand {
    /// table score / T
    pub base: f64,
    pub inn: u16,
    pub out: u16,
    pub feat: u16,
}
impl Policy {
    pub fn logit(&self, c: &Cand) -> f64 {
        c.base + self.w[usize::from(c.inn)] - self.w[usize::from(c.out)]
            + self.feat[usize::from(c.feat)]
    }
}
pub fn code([a, b, c]: Triple) -> u16 {
    ((a * N + b) * N + c) as u16
}

#[derive(Clone, Default)]
pub struct Step {
    pub cands: Vec<Cand>,
    pub chosen: usize,
}
/// A rollout: its steps, the credited prefix length and its value.
#[derive(Clone)]
pub struct Seq {
    pub steps: Vec<Step>,
    pub len: usize,
    pub value: f64,
}
impl Default for Seq {
    fn default() -> Self {
        Seq {
            steps: Vec::new(),
            len: 0,
            value: f64::NEG_INFINITY,
        }
    }
}
/// Rosin's adapt: raise the log-probability of the credited prefix of `seq` under `pol`, with
/// the probabilities of the policy before the update.
pub fn adapt(pol: &mut Policy, seq: &Seq, alpha: f64, logits: &mut Vec<f64>) {
    let old = pol.clone();
    for step in &seq.steps[..seq.len] {
        logits.clear();
        logits.extend(step.cands.iter().map(|c| old.logit(c)));
        let top = logits.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        for l in logits.iter_mut() {
            *l = (*l - top).exp();
        }
        let scale = alpha / logits.iter().sum::<f64>();
        for (c, &e) in step.cands.iter().zip(logits.iter()) {
            let p = scale * e;
            pol.w[usize::from(c.inn)] -= p;
            pol.w[usize::from(c.out)] += p;
            pol.feat[usize::from(c.feat)] -= p;
        }
        let c = step.cands[step.chosen];
        pol.w[usize::from(c.inn)] += alpha;
        pol.w[usize::from(c.out)] -= alpha;
        pol.feat[usize::from(c.feat)] += alpha;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adapt_raises_the_credited_move_and_conserves_mass() {
        let cands: Vec<Cand> = (0..5u16)
            .map(|k| Cand {
                base: f64::from(k) * 0.3,
                inn: 100 + k,
                out: 7,
                feat: k % 2,
            })
            .collect();
        let seq = Seq {
            steps: vec![Step { cands, chosen: 1 }],
            len: 1,
            value: 0.,
        };
        let mut pol = Policy {
            w: vec![0.; N * N * N],
            feat: vec![0.; FEATURES],
        };
        let p = |pol: &Policy, j: usize| {
            let z: f64 = seq.steps[0].cands.iter().map(|c| pol.logit(c).exp()).sum();
            pol.logit(&seq.steps[0].cands[j]).exp() / z
        };
        let before = p(&pol, 1);
        adapt(&mut pol, &seq, 1., &mut Vec::new());
        assert!(p(&pol, 1) > before);
        // every candidate removes the same edge: its code gets +p summed - 1 = 0
        assert!(pol.w[7].abs() < 1e-12);
        let total: f64 = pol.w.iter().sum::<f64>() + pol.feat.iter().sum::<f64>();
        assert!(total.abs() < 1e-12);
    }
}
