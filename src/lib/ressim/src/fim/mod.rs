/// Writes one FIM diagnostic trace line, and formats it only when
/// [`ReservoirSimulator::fim_trace_is_read`](crate::ReservoirSimulator::fim_trace_is_read) says
/// someone reads it: the arguments of an unread line are not evaluated, so they must not have side
/// effects. Work done only to feed a line, outside its arguments, needs the same guard (#268).
///
/// Defined before the module declarations, so every module under `fim` sees it.
macro_rules! fim_trace {
    ($sim:expr, $verbose:expr, $($arg:tt)*) => {
        if $sim.fim_trace_is_read($verbose) {
            #[cfg(test)]
            crate::fim::diagnostic_work::note(crate::fim::diagnostic_work::Kind::TraceLine);
            let line = format!($($arg)*);
            $sim.append_fim_trace_line(&line);
            #[cfg(not(target_arch = "wasm32"))]
            if $verbose {
                eprintln!("{}", line);
            }
        }
    };
}

pub(crate) mod assembly;
pub(crate) mod assembly_ad;
#[cfg(test)]
pub(crate) mod diagnostic_work;
pub(crate) mod flash;
pub(crate) mod flash_ad;
pub(crate) mod flow_resv;
pub(crate) mod flux;
#[cfg(test)]
pub(crate) mod jacobian_audit;
pub(crate) mod layout;
pub(crate) mod linear;
pub(crate) mod newton;
#[cfg(test)]
pub(crate) mod numjac;
pub(crate) mod properties;
pub(crate) mod scaling;
pub(crate) mod state;
pub(crate) mod timestep;
// Native-only: every call site is already `#[cfg(not(target_arch = "wasm32"))]`, and the sink
// writes to the filesystem, so compiling it for wasm only produced dead `std::fs` code.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) mod trace_sink;
pub(crate) mod wells;
pub(crate) mod wells_ad;
pub(crate) mod wells_inner;

#[cfg(test)]
mod tests;
