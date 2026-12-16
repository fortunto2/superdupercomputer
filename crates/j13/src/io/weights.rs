//! Proposal checkpoints: a JSON manifest from export_weights.py and its f32 blob.
use crate::search::{
    neural::{EqNet, PairNet, Tensor, Weights},
    proposal::{Cram, Model},
};
use serde::Deserialize;
use std::{collections::HashMap, fs, path::Path};

#[derive(Deserialize)]
struct Header {
    version: u32,
    kind: String,
    blob: String,
    tensors: HashMap<String, Spec>,
}
#[derive(Deserialize)]
struct Spec {
    offset: usize,
    shape: Vec<usize>,
}
impl Model {
    /// Load a factory once. Workers clone its pre-sized buffers at startup.
    pub fn load(path: &Path, beta: f32) -> Result<Self, String> {
        let h: Header = serde_json::from_slice(&fs::read(path).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        if h.version != 1 {
            return Err("unsupported manifest version".into());
        }
        let bytes = fs::read(path.with_file_name(h.blob)).map_err(|e| e.to_string())?;
        let mut w = Weights::new();
        for (name, s) in h.tensors {
            let size = s
                .shape
                .iter()
                .try_fold(4usize, |x, y| x.checked_mul(*y))
                .ok_or("oversize tensor")?;
            let end = s.offset.checked_add(size).ok_or("invalid tensor offset")?;
            let raw = bytes.get(s.offset..end).ok_or("truncated weights")?;
            let data: Vec<_> = raw
                .as_chunks::<4>()
                .0
                .iter()
                .map(|b| f32::from_le_bytes(*b))
                .collect();
            if data.iter().any(|v| !v.is_finite()) {
                return Err(format!("nonfinite tensor {name}"));
            }
            w.insert(
                name,
                Tensor {
                    data,
                    shape: s.shape,
                },
            );
        }
        let model = match h.kind.as_str() {
            "cram" => Self::Cram(Cram::new(w.remove("W").ok_or("missing W")?.data, beta)?),
            "eq" => Self::Eq(Box::new(EqNet::load(&mut w)?)),
            "pair" => Self::Pair(Box::new(PairNet::load(&mut w)?)),
            _ => return Err("unknown proposal".into()),
        };
        if !w.is_empty() {
            return Err("unrecognized tensors in checkpoint".into());
        }
        Ok(model)
    }
}
