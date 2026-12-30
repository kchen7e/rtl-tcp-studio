use std::sync::Arc;

use tokio::sync::broadcast;

use super::model::SpectrumFrame;

#[derive(Clone)]
pub struct SpectrumState {
    spectrum_tx: broadcast::Sender<Arc<SpectrumFrame>>,
}

impl SpectrumState {
    pub fn new() -> Self {
        let (spectrum_tx, _) = broadcast::channel(16);
        Self { spectrum_tx }
    }

    pub fn subscribe(&self) -> broadcast::Receiver<Arc<SpectrumFrame>> {
        self.spectrum_tx.subscribe()
    }

    pub fn publish(&self, frame: SpectrumFrame) {
        let _ = self.spectrum_tx.send(Arc::new(frame));
    }
}

impl Default for SpectrumState {
    fn default() -> Self {
        Self::new()
    }
}
