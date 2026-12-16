//! Score: tau - log1p(minimum covers) / log1p(CAP) - (components - 1), and Tight.
use super::cover::{Covers, CAP};
use super::hypergraph::{Cell, Hypergraph};
use serde::Serialize;

#[derive(Copy, Clone, Debug, Serialize)]
pub struct Score {
    pub tau: usize,
    /// minimum covers, capped at CAP
    pub count: u32,
    pub components: usize,
    /// vertices of positive degree
    pub used: usize,
    pub value: f64,
}
impl Score {
    /// Connected, spans the cell's n vertices, tau = (3n + 3m + 1) / 13 or more.
    pub fn tight(self, cell: Cell) -> bool {
        self.used == cell.n && self.components == 1 && 13 * self.tau > 3 * (cell.n + cell.m)
    }
}

/// Score from its parts.
pub fn value(tau: usize, count: u32, components: usize) -> f64 {
    tau as f64 - (count as f64).ln_1p() / (CAP as f64).ln_1p() - (components as f64 - 1.0)
}

impl Hypergraph {
    pub fn score(&self) -> Score {
        let covers = self.cover_search();
        let tau = covers.tau();
        self.evaluate(&covers, tau)
    }
    /// The score when tau is `lower` or `lower + 1` (true after adding one edge to a graph of
    /// tau `lower`); `covers` are this graph's.
    pub(crate) fn evaluate(&self, covers: &Covers, lower: usize) -> Score {
        let mut tau = lower;
        let mut count = covers.count(tau);
        if count == 0 {
            tau += 1;
            count = covers.count(tau);
        }
        let (components, used) = self.components();
        Score {
            tau,
            count,
            components,
            used,
            value: value(tau, count, components),
        }
    }
}
