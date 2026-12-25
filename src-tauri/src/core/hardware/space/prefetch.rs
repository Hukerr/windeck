//! Only directory I/O runs ahead. The scan thread still consumes the original
//! DFS order, so hard-link ownership and large-file ties don't depend on timing.
use super::entries::{self, Entry, Reader};
use super::Pending;
use parking_lot::Mutex;
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc::{self, Receiver, Sender, SyncSender},
    Arc,
};
use std::thread;

// Bound both the work left at deeper levels and the payload of a single reply.
const MAX_OUTSTANDING: usize = 128;
const MAX_BATCH_BYTES: usize = 128 * 1024;

type Batch = Option<Vec<Entry>>;
pub(super) type Ticket = Receiver<Batch>;
type Job = (PathBuf, SyncSender<Batch>);

pub(super) fn worker_count(root: &Path) -> usize {
    let cores = thread::available_parallelism().map_or(1, usize::from);
    if cores < 2 || !entries::can_prefetch(root) {
        return 0;
    }
    cores.min(6)
}

// Never use a prefix. Stream oversized directories or retry a failed read on
// the coordinator, which owns error reporting and the logical-size fallback.
fn read_batch(reader: &mut Reader, dir: &Path, cancel: &AtomicBool) -> Batch {
    let mut rows = Vec::new();
    let mut bytes = 0;
    reader
        .list(dir, |row| {
            bytes += size_of::<Entry>() + row.name.capacity();
            if bytes > MAX_BATCH_BYTES || cancel.load(Ordering::Relaxed) {
                return false;
            }
            rows.push(row);
            true
        })
        .ok()?;
    (!reader.logical && bytes <= MAX_BATCH_BYTES && !cancel.load(Ordering::Relaxed)).then_some(rows)
}

pub(super) struct Pool {
    jobs: Sender<Job>,
    window: usize,
    outstanding: usize,
}

impl Pool {
    pub(super) fn start<'s>(
        scope: &'s thread::Scope<'s, '_>,
        workers: usize,
        cancel: &'s AtomicBool,
    ) -> Self {
        let (jobs, queue) = mpsc::channel::<Job>();
        let queue = Arc::new(Mutex::new(queue));
        let mut active = 0;
        for _ in 0..workers {
            let queue = queue.clone();
            let worker = thread::Builder::new().spawn_scoped(scope, move || {
                let mut reader = Reader::default();
                loop {
                    // Release the shared queue before doing any I/O.
                    let job = queue.lock().recv();
                    let Ok((dir, reply)) = job else { break };
                    if cancel.load(Ordering::Relaxed) {
                        break;
                    }
                    let _ = reply.send(read_batch(&mut reader, &dir, cancel));
                }
            });
            if worker.is_err() {
                break;
            }
            active += 1;
        }
        Self {
            jobs,
            window: active * 2,
            outstanding: 0,
        }
    }

    pub(super) fn fill(&mut self, pending: &mut [Pending]) {
        for next in pending.iter_mut().rev().take(self.window) {
            if self.outstanding >= MAX_OUTSTANDING {
                break;
            }
            if next.ticket.is_none() {
                let (send, receive) = mpsc::sync_channel(1);
                if self.jobs.send((next.path.clone(), send)).is_err() {
                    self.window = 0;
                    break;
                }
                next.ticket = Some(receive);
                self.outstanding += 1;
            }
        }
    }

    pub(super) fn take(&mut self, reply: Ticket) -> Batch {
        self.outstanding -= 1;
        reply.recv().ok().flatten()
    }
}
