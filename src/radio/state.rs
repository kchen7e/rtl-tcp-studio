use std::sync::{Arc, Mutex};

use tokio::sync::broadcast;

use super::model::{RadioConfig, RadioSettings, SpectrumFrame};

#[derive(Clone)]
pub struct RadioState {
    config: Arc<Mutex<RadioConfig>>,
    settings: Arc<Mutex<RadioSettings>>,
    pub(super) spectrum_tx: broadcast::Sender<Arc<SpectrumFrame>>,
    pub(super) audio_tx: broadcast::Sender<Arc<Vec<u8>>>,
}

impl RadioState {
    pub fn new(config: RadioConfig) -> Self {
        let (spectrum_tx, _) = broadcast::channel(16);
        let (audio_tx, _) = broadcast::channel(64);
        Self {
            config: Arc::new(Mutex::new(config)),
            settings: Arc::new(Mutex::new(RadioSettings::default())),
            spectrum_tx,
            audio_tx,
        }
    }

    pub fn config(&self) -> RadioConfig {
        *self
            .config
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn set_config(&self, config: RadioConfig) {
        *self
            .config
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = config;
    }

    pub fn settings(&self) -> RadioSettings {
        *self
            .settings
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn set_settings(&self, settings: RadioSettings) {
        *self
            .settings
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = settings;
    }

    pub fn subscribe_spectrum(&self) -> broadcast::Receiver<Arc<SpectrumFrame>> {
        self.spectrum_tx.subscribe()
    }

    pub fn subscribe_audio(&self) -> broadcast::Receiver<Arc<Vec<u8>>> {
        self.audio_tx.subscribe()
    }
}
