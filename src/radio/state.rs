use std::sync::{Arc, Mutex};

use tokio::sync::broadcast;

use super::model::{RadioConfig, RadioSettings};

#[derive(Clone)]
pub struct RadioState {
    config: Arc<Mutex<RadioConfig>>,
    settings: Arc<Mutex<RadioSettings>>,
    pub(super) audio_tx: broadcast::Sender<Arc<Vec<u8>>>,
}

impl RadioState {
    pub fn new(config: RadioConfig) -> Self {
        let (audio_tx, _) = broadcast::channel(64);
        Self {
            config: Arc::new(Mutex::new(config)),
            settings: Arc::new(Mutex::new(RadioSettings::default())),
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

    pub fn subscribe_audio(&self) -> broadcast::Receiver<Arc<Vec<u8>>> {
        self.audio_tx.subscribe()
    }
}
