use std::sync::{Arc, Mutex, MutexGuard};

use serde::Serialize;

use crate::{
    radar::RadarState,
    radio::{Modulation, RadioConfig, RadioState, RadioWorkerGuard, validate_radio_config},
    sdr,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ReceiverMode {
    Radar,
    Radio,
}

#[derive(Clone, Debug, Serialize)]
pub struct ReceiverStatus {
    pub mode: ReceiverMode,
    pub radio: RadioConfig,
    pub sdr_enabled: bool,
}

struct ControllerInner {
    mode: ReceiverMode,
    radar_worker: Option<sdr::WorkerGuard>,
    radio_worker: Option<RadioWorkerGuard>,
}

#[derive(Clone)]
pub struct ReceiverController {
    inner: Arc<Mutex<ControllerInner>>,
    radar: RadarState,
    radio: RadioState,
    sdr_enabled: bool,
}

impl ReceiverController {
    pub fn new(
        radar: RadarState,
        radio: RadioState,
        sdr_enabled: bool,
        initial_radio_config: RadioConfig,
    ) -> Self {
        let radar_worker = sdr_enabled.then(|| sdr::WorkerGuard::start(radar.clone()));
        let inner = ControllerInner {
            mode: ReceiverMode::Radar,
            radar_worker,
            radio_worker: None,
        };

        if sdr_enabled {
            radio.set_config(initial_radio_config);
        }

        Self {
            inner: Arc::new(Mutex::new(inner)),
            radar,
            radio,
            sdr_enabled,
        }
    }

    fn lock_inner(&self) -> MutexGuard<'_, ControllerInner> {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn status_for(&self, mode: ReceiverMode) -> ReceiverStatus {
        ReceiverStatus {
            mode,
            radio: self.radio.config(),
            sdr_enabled: self.sdr_enabled,
        }
    }

    pub fn status(&self) -> ReceiverStatus {
        let inner = self.lock_inner();
        self.status_for(inner.mode)
    }

    pub fn radar(&self) -> RadarState {
        self.radar.clone()
    }

    pub fn radio(&self) -> RadioState {
        self.radio.clone()
    }

    pub fn activate_radio(&self, config: RadioConfig) -> Result<ReceiverStatus, String> {
        validate_radio_config(&config)?;

        let mut inner = self.lock_inner();
        self.radio.set_config(config);

        if inner.mode == ReceiverMode::Radio {
            if let Some(worker) = &inner.radio_worker {
                worker.retune(config);
            }
            return Ok(self.status_for(ReceiverMode::Radio));
        }

        if self.sdr_enabled {
            if let Some(worker) = inner.radar_worker.take() {
                worker.stop();
            }
            inner.radio_worker = Some(RadioWorkerGuard::start(self.radio.clone(), config));
        }
        inner.mode = ReceiverMode::Radio;

        Ok(self.status_for(ReceiverMode::Radio))
    }

    pub fn set_modulation(&self, modulation: Modulation) -> Result<ReceiverStatus, String> {
        let inner = self.lock_inner();
        if inner.mode != ReceiverMode::Radio {
            return Err("switch to Radio mode before changing modulation".to_owned());
        }

        let mut config = self.radio.config();
        if config.modulation == modulation {
            return Ok(self.status_for(ReceiverMode::Radio));
        }
        config.modulation = modulation;
        validate_radio_config(&config)?;
        self.radio.set_config(config);
        if let Some(worker) = &inner.radio_worker {
            worker.retune(config);
        }
        Ok(self.status_for(ReceiverMode::Radio))
    }

    pub fn activate_radar(&self) -> Result<ReceiverStatus, String> {
        let mut inner = self.lock_inner();
        if inner.mode == ReceiverMode::Radar {
            return Ok(self.status_for(ReceiverMode::Radar));
        }

        if self.sdr_enabled {
            if let Some(worker) = inner.radio_worker.take() {
                worker.stop();
            }
            inner.radar_worker = Some(sdr::WorkerGuard::start(self.radar.clone()));
        }
        inner.mode = ReceiverMode::Radar;

        Ok(self.status_for(ReceiverMode::Radar))
    }

    pub fn shutdown(&self) {
        let (radar_worker, radio_worker) = {
            let mut inner = self.lock_inner();
            (inner.radar_worker.take(), inner.radio_worker.take())
        };
        drop(radar_worker);
        drop(radio_worker);
    }
}
