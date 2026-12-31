//! Bounded processing of already captured, authorized views.

use crate::{Delivery, Error, Ticket};
use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};

/// Host-controlled limits for one parallel processing batch.
///
/// These limits bound the scheduler, not the caller's callback allocations,
/// computation time, external I/O, or copies of views. Callbacks are trusted
/// application code and are not sandboxed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParallelLimits {
    /// Maximum concurrently executing callbacks, from 1 to 64 inclusive.
    pub workers: usize,
    /// Maximum number of submitted tickets, from 1 to 65,536 inclusive.
    pub jobs: usize,
}

impl ParallelLimits {
    /// Hard ceiling for the number of concurrent callbacks.
    pub const MAX_WORKERS: usize = 64;

    /// Hard ceiling for tickets in one batch.
    pub const MAX_JOBS: usize = 65_536;
}

impl Default for ParallelLimits {
    fn default() -> Self {
        Self {
            workers: 4,
            jobs: 256,
        }
    }
}

/// Failure to schedule or complete a batch.
///
/// Every supplied ticket is consumed, including on failure. Invalid limits,
/// excess jobs, unsupported targets and thread creation failures are reported
/// before any callback starts. A worker failure may occur after callbacks have
/// started; no transaction or rollback of their side effects is promised.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParallelError {
    /// A configured worker or job count is zero or above the hard ceiling.
    InvalidLimits,
    /// More tickets were submitted than the caller's configured job limit.
    TooManyJobs {
        /// Actual number of submitted tickets.
        submitted: usize,
        /// Configured maximum number of tickets.
        limit: usize,
    },
    /// Native parallel processing is not available on this target.
    Unsupported,
    /// Failed to reserve scheduler storage.
    Allocation,
    /// The operating system refused to create a worker thread.
    SpawnFailed(std::io::ErrorKind),
    /// An unexpected scheduler or worker failure occurred.
    WorkerPanicked,
}

impl fmt::Display for ParallelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Spanvisor parallel batch: {self:?}")
    }
}

impl std::error::Error for ParallelError {}

/// One ticket's delivery or processing failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParallelJobError {
    /// The ticket was foreign, incomplete, or otherwise not deliverable.
    Delivery(Error),
    /// The callback panicked under an unwinding panic strategy.
    ///
    /// Process aborts, non-returning callbacks, failing panic hooks and panic
    /// payload destructors that themselves panic cannot reliably be recovered.
    /// Panic hooks may still emit diagnostic messages.
    Panicked,
}

impl fmt::Display for ParallelJobError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Spanvisor parallel job: {self:?}")
    }
}

impl std::error::Error for ParallelJobError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Delivery(error) => Some(error),
            Self::Panicked => None,
        }
    }
}

fn run_job<T, F>(
    delivery: &Delivery,
    index: usize,
    ticket: Ticket,
    process: &F,
) -> Result<T, ParallelJobError>
where
    F: Fn(usize, &[&[u8]]) -> T,
{
    let views = delivery.open(ticket).map_err(ParallelJobError::Delivery)?;
    catch_unwind(AssertUnwindSafe(|| process(index, &views)))
        .map_err(|_| ParallelJobError::Panicked)
}

impl Delivery {
    /// Consume a batch of tickets and process delivered windows concurrently.
    ///
    /// Results preserve submission order, regardless of callback completion
    /// order. A foreign or unreached ticket produces a per-job error and never
    /// invokes the callback. Workers borrow the existing private capture and
    /// receive exact ticket windows, so no additional decode or payload copy
    /// is performed by the scheduler.
    ///
    /// At most `min(limits.workers, tickets.len())` callbacks run concurrently.
    /// If that number is one, processing stays on the calling thread. Empty
    /// batches succeed without starting threads. WebAssembly targets support
    /// serial processing but report [ParallelError::Unsupported] for a
    /// genuinely parallel batch.
    ///
    /// Callbacks must be trusted, thread-safe, finite-duration Rust code. A
    /// callback's result may itself be a `Result`; the scheduler does not
    /// interpret application errors. Panics that unwind from a callback are
    /// reported as a per-job error, not allowed to stop other ordinary jobs.
    ///
    /// ```
    /// use spanvisor::{Goal, Limits, Need, ParallelLimits, Plan, Verdict};
    ///
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// let mut plan = Plan::new(1, 4, Goal::Prefix(4), Limits::default())?;
    /// plan.member(0, 0..4)?;
    /// let grant = plan.grant(0, 0..4, Need::Preview)?;
    /// let a = plan.request(&[grant.window(0..2)?])?;
    /// let b = plan.request(&[grant.window(2..4)?])?;
    /// let mut tap = plan.begin()?;
    /// tap.push(1, 0, b"abcd")?;
    /// let delivery = tap.finish(1, Verdict::Unchecked)?;
    /// let results = delivery.process_parallel(
    ///     vec![a, b],
    ///     ParallelLimits { workers: 1, jobs: 2 },
    ///     |parts| parts.iter().map(|part| part.len()).sum::<usize>(),
    /// )?;
    /// assert_eq!(results, vec![Ok(2), Ok(2)]);
    /// # Ok(())
    /// # }
    /// ```
    pub fn process_parallel<T, F>(
        &self,
        tickets: Vec<Ticket>,
        limits: ParallelLimits,
        process: F,
    ) -> Result<Vec<Result<T, ParallelJobError>>, ParallelError>
    where
        T: Send,
        F: Fn(&[&[u8]]) -> T + Sync,
    {
        self.process_parallel_indexed(tickets, limits, |_, parts| process(parts))
    }

    /// Like [`Self::process_parallel`], with the original zero-based ticket
    /// index provided to each callback. The index lets a trusted host dispatch
    /// different consumer operations without inspecting or tagging payload bytes.
    /// All scheduling, authorization, failure and ownership rules are identical.
    pub fn process_parallel_indexed<T, F>(
        &self,
        tickets: Vec<Ticket>,
        limits: ParallelLimits,
        process: F,
    ) -> Result<Vec<Result<T, ParallelJobError>>, ParallelError>
    where
        T: Send,
        F: Fn(usize, &[&[u8]]) -> T + Sync,
    {
        if limits.workers == 0
            || limits.workers > ParallelLimits::MAX_WORKERS
            || limits.jobs == 0
            || limits.jobs > ParallelLimits::MAX_JOBS
        {
            return Err(ParallelError::InvalidLimits);
        }
        if tickets.len() > limits.jobs {
            return Err(ParallelError::TooManyJobs {
                submitted: tickets.len(),
                limit: limits.jobs,
            });
        }
        let workers = limits.workers.min(tickets.len());
        if workers <= 1 {
            let mut output = Vec::new();
            output
                .try_reserve_exact(tickets.len())
                .map_err(|_| ParallelError::Allocation)?;
            for (index, ticket) in tickets.into_iter().enumerate() {
                output.push(run_job(self, index, ticket, &process));
            }
            return Ok(output);
        }
        #[cfg(target_family = "wasm")]
        {
            Err(ParallelError::Unsupported)
        }
        #[cfg(not(target_family = "wasm"))]
        {
            native::process(self, tickets, workers, &process)
        }
    }
}

#[cfg(not(target_family = "wasm"))]
mod native {
    use super::{ParallelError, ParallelJobError, run_job};
    use crate::{Delivery, Ticket};
    use std::sync::{Condvar, Mutex};
    use std::thread;

    #[derive(Clone, Copy, PartialEq)]
    enum Start {
        Pending,
        Ready,
        Cancelled,
    }

    pub(super) fn process<T, F>(
        delivery: &Delivery,
        tickets: Vec<Ticket>,
        workers: usize,
        process: &F,
    ) -> Result<Vec<Result<T, ParallelJobError>>, ParallelError>
    where
        T: Send,
        F: Fn(usize, &[&[u8]]) -> T + Sync,
    {
        let count = tickets.len();
        let mut slots = Vec::new();
        slots
            .try_reserve_exact(count)
            .map_err(|_| ParallelError::Allocation)?;
        slots.resize_with(count, || None);
        let output = Mutex::new(slots);
        let queue = Mutex::new(tickets.into_iter().enumerate());

        // A worker must not invoke the callback before all threads have been
        // successfully created. The start gate allows a transactional launch.
        let start = Mutex::new(Start::Pending);
        let ready = Condvar::new();

        // Allocate the ordered output before launching any callback.
        let mut results = Vec::new();
        results
            .try_reserve_exact(count)
            .map_err(|_| ParallelError::Allocation)?;

        thread::scope(|scope| {
            let mut handles = Vec::new();
            handles
                .try_reserve_exact(workers)
                .map_err(|_| ParallelError::Allocation)?;
            let mut spawn_error = None;
            for _ in 0..workers {
                let handle = thread::Builder::new().spawn_scoped(scope, || {
                    let state = start.lock().map_err(|_| ParallelError::WorkerPanicked)?;
                    let state = ready
                        .wait_while(state, |state| *state == Start::Pending)
                        .map_err(|_| ParallelError::WorkerPanicked)?;
                    if *state == Start::Cancelled {
                        return Ok(());
                    }
                    drop(state);
                    loop {
                        let next = queue
                            .lock()
                            .map_err(|_| ParallelError::WorkerPanicked)?
                            .next();
                        let Some((index, ticket)) = next else {
                            break;
                        };

                        // No scheduler locks are held while the consumer runs.
                        let result = run_job(delivery, index, ticket, process);
                        output.lock().map_err(|_| ParallelError::WorkerPanicked)?[index] =
                            Some(result);
                    }
                    Ok(())
                });
                match handle {
                    Ok(handle) => handles.push(handle),
                    Err(error) => {
                        spawn_error = Some(ParallelError::SpawnFailed(error.kind()));
                        break;
                    }
                }
            }

            {
                let mut state = start.lock().unwrap_or_else(|err| err.into_inner());
                *state = if spawn_error.is_some() {
                    Start::Cancelled
                } else {
                    Start::Ready
                };
                ready.notify_all();
            }

            // Join every thread even when an earlier worker failed. In
            // particular, don't let the scope auto-join a panicking worker.
            let mut failure = spawn_error;
            for handle in handles {
                match handle.join() {
                    Ok(Ok(())) => {}
                    Ok(Err(error)) => {
                        failure.get_or_insert(error);
                    }
                    Err(_) => {
                        failure.get_or_insert(ParallelError::WorkerPanicked);
                    }
                }
            }
            failure.map_or(Ok(()), Err)
        })?;

        for slot in output
            .into_inner()
            .map_err(|_| ParallelError::WorkerPanicked)?
        {
            results.push(slot.ok_or(ParallelError::WorkerPanicked)?);
        }
        Ok(results)
    }
}
