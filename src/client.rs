use std::sync::{Arc, Mutex};

/// One active receiver UI per backend instance. The token belongs to the page
/// that owns the control WebSocket and is required by every other API, SSE or
/// WebSocket connection.
#[derive(Clone, Default)]
pub struct ClientGate {
    active: Arc<Mutex<Option<String>>>,
}

impl ClientGate {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn try_acquire(&self) -> Option<String> {
        let mut active = self.lock_active();
        if active.is_some() {
            return None;
        }

        let token = format!("{:032x}", rand::random::<u128>());
        *active = Some(token.clone());
        Some(token)
    }

    pub fn release(&self, token: &str) {
        let mut active = self.lock_active();
        if active.as_deref() == Some(token) {
            *active = None;
        }
    }

    pub fn is_owner(&self, token: &str) -> bool {
        self.lock_active().as_deref() == Some(token)
    }

    #[cfg(test)]
    pub(crate) fn force_acquire(&self, token: &str) -> bool {
        let mut active = self.lock_active();
        if active.is_some() {
            return false;
        }
        *active = Some(token.to_owned());
        true
    }

    fn lock_active(&self) -> std::sync::MutexGuard<'_, Option<String>> {
        self.active
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_one_client_can_hold_the_receiver() {
        let gate = ClientGate::new();
        let token = gate.try_acquire().expect("the receiver starts available");

        assert!(gate.is_owner(&token));
        assert!(gate.try_acquire().is_none());
        assert!(!gate.is_owner("not-the-owner"));

        gate.release("not-the-owner");
        assert!(gate.is_owner(&token));

        gate.release(&token);
        assert!(!gate.is_owner(&token));
        assert!(gate.try_acquire().is_some());
    }
}
