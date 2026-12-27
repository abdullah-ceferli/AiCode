//! Structured tasks shared by the interpreter and native exports. A task
//! owns its inputs and reservations. Dropping a frame always joins its workers.
use super::*;
use crate::{files::MAX_OPS, network::MAX_CALLS};
use std::thread::{Builder, JoinHandle};

struct Reservation {
    steps: usize,
    items: usize,
    text: usize,
    network: usize,
    files: usize,
}

impl Reservation {
    fn remaining(b: &Budget) -> Self {
        Self {
            steps: b.steps,
            items: MAX_ITEMS - b.items,
            text: b.text_left,
            network: MAX_CALLS - b.net_ops,
            files: MAX_OPS - b.file_ops,
        }
    }
    fn reserve(b: &mut Budget) -> Self {
        let mut slice = Self::remaining(b);
        slice.steps = slice.steps.min(MAX_STEPS / 10);
        slice.items = slice.items.min(MAX_ITEMS / 10);
        slice.text = slice.text.min(MAX_TEXT_BYTES / 8);
        slice.network = slice.network.min(2);
        slice.files = slice.files.min(16);
        b.steps -= slice.steps;
        b.items += slice.items;
        b.text_left -= slice.text;
        b.net_ops += slice.network;
        b.file_ops += slice.files;
        slice
    }
    fn release(self, b: &mut Budget) {
        b.steps += self.steps;
        b.items -= self.items;
        b.text_left += self.text;
        b.net_ops -= self.network;
        b.file_ops -= self.files;
    }
}

pub(crate) struct Task<T>(Option<JoinHandle<(Reservation, Result<T>)>>);

impl<T: Send + 'static> Task<T> {
    pub fn start(
        b: &mut Budget,
        pc: usize,
        work: impl FnOnce(&mut Budget) -> Result<T> + Send + 'static,
    ) -> Result<Self> {
        b.tasks_left = b.tasks_left.checked_sub(1).ok_or_else(|| {
            runtime(
                pc,
                "task_limit",
                "At most eight tasks per run. Workers cannot spawn tasks.",
            )
        })?;
        let mut access = b.access.clone();
        // Transactions belong to the calling thread. Workers may read files
        // and use granted network origins but cannot race local writes.
        access.files_read_only = true;
        access.database = None;
        let slice = Reservation::reserve(b);
        let handle = Builder::new()
            .name("aicode-worker".into())
            .stack_size(4 * 1024 * 1024)
            .spawn(move || {
                let mut child = Budget {
                    access,
                    io: Default::default(),
                    tasks_left: 0,
                    net_ops: MAX_CALLS - slice.network,
                    file_ops: MAX_OPS - slice.files,
                    steps: slice.steps,
                    items: MAX_ITEMS - slice.items,
                    text_left: slice.text,
                };
                let answer = work(&mut child);
                (Reservation::remaining(&child), answer)
            })
            .map_err(|_| runtime(pc, "task_start", "Unable to start a worker."))?;
        Ok(Self(Some(handle)))
    }

    pub fn wait(&mut self, b: &mut Budget, pc: usize) -> Result<T> {
        let handle = self.0.take().expect("single checked await");
        let (unused, result) = handle
            .join()
            .map_err(|_| runtime(pc, "task_failed", "Worker stopped unexpectedly."))?;
        unused.release(b);
        result
    }
}

impl<T> Drop for Task<T> {
    fn drop(&mut self) {
        if let Some(handle) = self.0.take() {
            let _ = handle.join();
        }
    }
}
