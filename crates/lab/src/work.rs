//! Work beside the window: a thread for each kind of picture, which does the newest request alone
//! and shares it out over most of the cores.

use std::{
    marker::PhantomData,
    sync::{
        atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed},
        mpsc::{channel, Receiver, Sender},
        Arc, Condvar, Mutex,
    },
};

/// Requests of kind `Q`, answered with as many `A` as the work gives, coarse ones first.
pub struct Worker<Q, A> {
    desk: Arc<Desk<Q>>,
    answers: Receiver<A>,
    of: PhantomData<fn(Q) -> A>,
}

struct Desk<Q> {
    /// The newest request not begun, and whether the window has gone.
    newest: Mutex<(Option<Q>, bool)>,
    wake: Condvar,
    asked: AtomicU64,
    done: AtomicU64,
}

/// One request being worked on.
pub struct Turn<'a, A> {
    asked: &'a AtomicU64,
    number: u64,
    answers: &'a Sender<A>,
    repaint: &'a (dyn Fn() + Sync),
}

impl<A> Turn<'_, A> {
    pub fn give(&self, answer: A) {
        // (Nobody listens once the window is closed.)
        let _ = self.answers.send(answer);
        (self.repaint)();
    }

    /// `make(0..n)` in order, on most of the cores. `None` if the request went stale.
    pub fn share<T: Send>(&self, n: usize, make: impl Fn(usize) -> T + Sync) -> Option<Vec<T>> {
        let next = AtomicUsize::new(0);
        let threads = std::thread::available_parallelism().map_or(2, |n| n.get()).saturating_sub(2).max(1);
        // (Not `self`, whose answers needn't be fit to share.)
        let (asked, number) = (self.asked, self.number);
        let stale = || asked.load(Relaxed) != number;
        let mut parts: Vec<(usize, T)> = std::thread::scope(|scope| {
            let jobs: Vec<_> = (0..threads.min(n))
                .map(|_| {
                    scope.spawn(|| {
                        let mut made = Vec::new();
                        while !stale() {
                            let i = next.fetch_add(1, Relaxed);
                            if i >= n {
                                break;
                            }
                            made.push((i, make(i)));
                        }
                        made
                    })
                })
                .collect();
            jobs.into_iter().flat_map(|j| j.join().expect("the work doesn't panic")).collect()
        });
        if parts.len() < n {
            return None;
        }
        parts.sort_unstable_by_key(|(i, _)| *i);
        Some(parts.into_iter().map(|(_, t)| t).collect())
    }
}

impl<Q: Send + 'static, A: Send + 'static> Worker<Q, A> {
    /// `work` answers a request through its [`Turn`]; `repaint` is called at each answer.
    pub fn new(repaint: impl Fn() + Send + Sync + 'static, work: impl Fn(&Q, &Turn<A>) + Send + 'static) -> Self {
        let desk = Arc::new(Desk { newest: Mutex::new((None, false)), wake: Condvar::new(), asked: AtomicU64::new(0), done: AtomicU64::new(0) });
        let (sender, answers) = channel();
        let there = desk.clone();
        std::thread::spawn(move || loop {
            let (request, number) = {
                let mut newest = there.newest.lock().unwrap();
                loop {
                    if newest.1 {
                        return;
                    }
                    if let Some(request) = newest.0.take() {
                        break (request, there.asked.load(Relaxed));
                    }
                    newest = there.wake.wait(newest).unwrap();
                }
            };
            work(&request, &Turn { asked: &there.asked, number, answers: &sender, repaint: &repaint });
            there.done.store(number, Relaxed);
            repaint();
        });
        Worker { desk, answers, of: PhantomData }
    }

    /// Asks for this, and no longer for what was asked before.
    pub fn ask(&self, request: Q) {
        let mut newest = self.desk.newest.lock().unwrap();
        self.desk.asked.fetch_add(1, Relaxed);
        newest.0 = Some(request);
        self.desk.wake.notify_one();
    }

    /// The answers since the last call, oldest first.
    pub fn answers(&self) -> impl Iterator<Item = A> + '_ {
        self.answers.try_iter()
    }

    /// Whether the newest request isn't done.
    pub fn busy(&self) -> bool {
        self.desk.asked.load(Relaxed) != self.desk.done.load(Relaxed)
    }
}

impl<Q, A> Drop for Worker<Q, A> {
    fn drop(&mut self) {
        if let Ok(mut newest) = self.desk.newest.lock() {
            newest.1 = true;
            self.desk.asked.fetch_add(1, Relaxed);
            self.desk.wake.notify_one();
        }
    }
}

/// Waits for the last answer: for tests.
#[cfg(test)]
pub fn last<Q: Send + 'static, A: Send + 'static>(worker: &Worker<Q, A>) -> A {
    while worker.busy() {
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    worker.answers().last().expect("an answer")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_newest_request_is_the_one_answered() {
        let worker = Worker::new(|| (), |q: &u32, turn: &Turn<(u32, usize)>| {
            let Some(parts) = turn.share(50, |i| {
                std::thread::sleep(std::time::Duration::from_millis(1));
                i
            }) else { return };
            assert!(parts.iter().enumerate().all(|(i, p)| i == *p));
            turn.give((*q, parts.len()));
        });
        (0..20).for_each(|q| worker.ask(q));
        assert_eq!(last(&worker), (19, 50));
    }
}
