use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
use tokio::sync::Notify;

/// Cloneable cancellation; children observe parent cancellation (KERNEL-MVP #2).
#[derive(Clone, Debug)]
pub struct Cancellation {
    inner: Arc<Inner>,
}

#[derive(Debug)]
struct Inner {
    cancelled: AtomicBool,
    notify: Notify,
    parent: Option<Arc<Inner>>,
    children: Mutex<Vec<Weak<Inner>>>,
}

impl Default for Cancellation {
    fn default() -> Self {
        Self::new()
    }
}

impl Cancellation {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(Inner {
                cancelled: AtomicBool::new(false),
                notify: Notify::new(),
                parent: None,
                children: Mutex::new(Vec::new()),
            }),
        }
    }

    /// Child is cancelled when itself or any ancestor is cancelled.
    pub fn child(&self) -> Self {
        let child = Arc::new(Inner {
            cancelled: AtomicBool::new(false),
            notify: Notify::new(),
            parent: Some(self.inner.clone()),
            children: Mutex::new(Vec::new()),
        });
        self.inner
            .children
            .lock()
            .expect("cancel children poisoned")
            .push(Arc::downgrade(&child));
        Self { inner: child }
    }

    pub fn cancel(&self) {
        Self::cancel_tree(&self.inner);
    }

    fn cancel_tree(inner: &Arc<Inner>) {
        inner.cancelled.store(true, Ordering::Release);
        inner.notify.notify_waiters();
        let children: Vec<_> = inner
            .children
            .lock()
            .expect("cancel children poisoned")
            .iter()
            .filter_map(Weak::upgrade)
            .collect();
        for child in children {
            Self::cancel_tree(&child);
        }
    }

    pub fn is_cancelled(&self) -> bool {
        if self.inner.cancelled.load(Ordering::Acquire) {
            return true;
        }
        let mut parent = self.inner.parent.as_ref();
        while let Some(p) = parent {
            if p.cancelled.load(Ordering::Acquire) {
                return true;
            }
            parent = p.parent.as_ref();
        }
        false
    }

    pub async fn cancelled(&self) {
        // Subscribe *before* checking the flag so a cancel between check and
        // wait cannot drop the notification (notify_waiters does not buffer).
        loop {
            let notified = self.inner.notify.notified();
            if self.is_cancelled() {
                return;
            }
            notified.await;
        }
    }
}
