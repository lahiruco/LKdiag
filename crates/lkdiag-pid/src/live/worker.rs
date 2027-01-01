use super::{BATCH_EVERY, LiveBatch, LiveSession};
use std::{
    sync::mpsc::{Receiver, Sender, TryRecvError, channel},
    thread::JoinHandle,
    time::Duration,
};

/// The longest a command waits for its turn while nothing arrives.
const SLICE: Duration = Duration::from_millis(20);

type Job = Box<dyn FnOnce(&mut LiveSession) + Send>;

/// Runs a [`LiveSession`] on its own thread. Dropping it closes open sessions in the car and ends the connection.
pub struct Worker {
    jobs: Option<Sender<Job>>,
    thread: Option<JoinHandle<()>>,
}

#[derive(Debug, thiserror::Error)]
#[error("The connection has ended.")]
pub struct WorkerGone;

impl Worker {
    /// `on_batch` gets at most 15 batches per second, and the last one says why the connection ended.
    pub fn start(
        mut session: LiveSession,
        mut on_batch: impl FnMut(&mut LiveSession, LiveBatch) + Send + 'static,
    ) -> Self {
        let (jobs, inbox) = channel::<Job>();
        let thread = std::thread::spawn(move || {
            let ended = run(&mut session, &inbox, &mut on_batch);
            if let Some(reason) = ended {
                let batch = LiveBatch { ended: Some(reason), ..session.take_batch() };
                on_batch(&mut session, batch);
            }
        });
        Self { jobs: Some(jobs), thread: Some(thread) }
    }

    /// Runs `job` on the connection's thread and waits for its result.
    pub fn call<T: Send + 'static>(
        &self,
        job: impl FnOnce(&mut LiveSession) -> T + Send + 'static,
    ) -> Result<T, WorkerGone> {
        let (answer, result) = channel();
        let job: Job = Box::new(move |s| {
            let _ = answer.send(job(s));
        });
        self.jobs.as_ref().and_then(|j| j.send(job).ok()).ok_or(WorkerGone)?;
        result.recv().map_err(|_| WorkerGone)
    }
}

fn run(
    session: &mut LiveSession,
    inbox: &Receiver<Job>,
    on_batch: &mut impl FnMut(&mut LiveSession, LiveBatch),
) -> Option<String> {
    let (mut last, mut last_sent) = (Duration::ZERO, Duration::ZERO);
    loop {
        loop {
            match inbox.try_recv() {
                Ok(job) => job(session),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return None,
            }
        }
        if let Err(e) = session.step(session.now() + SLICE) {
            tracing::warn!("{e}");
            return Some(e.to_string());
        }
        if session.now() >= last + BATCH_EVERY {
            let now = session.now();
            let batch = session.take_batch();
            last = now;
            // Without news, one batch per second keeps the rates on screen right.
            if !batch.samples.is_empty() || !batch.states.is_empty() || now >= last_sent + Duration::from_secs(1) {
                last_sent = now;
                on_batch(session, batch);
            }
        }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.jobs = None;
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}
