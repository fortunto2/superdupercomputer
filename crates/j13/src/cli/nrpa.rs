//! `j13nn-cli --mode nrpa`: nests of NRPA over the swap heat bath from the --start graphs; band and
//! tight classes to the dump and events, one summary line.
use crate::ils::{read_starts, Writer};
use j13nn::search::nrpa::{nrpa, NrpaConfig};
use serde_json::json;
use std::{
    path::{Path, PathBuf},
    sync::Mutex,
};

/// Run the nests and print the summary line.
pub fn run(
    cfg: &NrpaConfig,
    starts: &[PathBuf],
    dump: Option<&Path>,
    events: Option<&Path>,
) -> Result<(), Box<dyn std::error::Error>> {
    let cell = cfg.swap.cell;
    let graphs = read_starts(starts, cell)?;
    let sink = Mutex::new(Writer::open(cell, cfg.seed, dump, events)?);
    let r = nrpa(cfg, &graphs, &sink)?;
    println!(
        "{}",
        json!({"mode":"nrpa","n":cell.n,"m":cell.m,"seed":cfg.seed,"freeze":cfg.freeze,"level":cfg.level,
        "iters":cfg.iters,"alpha":cfg.alpha,"length":cfg.swap.steps,"temp":cfg.swap.temp,"ecap":cfg.swap.ecap,
        "band":cfg.band,"star":cfg.star,"threads":cfg.threads,"budget":cfg.budget,"starts":graphs.len(),
        "secs":r.secs,"nests":r.nests,"rollouts":r.rollouts,"rollouts_per_s":r.rollouts as f64/r.secs,
        "hits":r.hits,"hits_per_100s":100.*r.hits as f64/r.secs,"tight_classes":r.tight_classes,
        "band_classes":r.band_classes,"new_best":r.new_best,"start_best":r.start_best,"best":r.best,
        "min_deficiency":r.min_deficiency,"star_gains":r.star_gains,"level1_calls":r.level1_calls,
        "level1_first10":r.level1_first10,"level1_last10":r.level1_last10,"level1_curve":r.level1_curve,
        "best_edges":r.best_edges})
    );
    Ok(())
}
