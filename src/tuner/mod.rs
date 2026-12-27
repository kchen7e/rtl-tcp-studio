use std::sync::{Arc, Mutex, MutexGuard};

use serde::Serialize;
use tokio::sync::watch;

use crate::{
    flight::{
        tracker::RadarState,
        tracking::{self, TrackingType},
        worker,
    },
    radio::{
        Modulation, RadioConfig, RadioSettings, RadioState, RadioWorkerGuard,
        validate_radio_config, validate_radio_settings,
    },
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
    pub settings: RadioSettings,
    pub tracking: &'static TrackingType,
    pub sdr_enabled: bool,
}

struct ControllerInner {
    mode: ReceiverMode,
    radar_worker: Option<worker::WorkerGuard>,
    radio_worker: Option<RadioWorkerGuard>,
}

#[derive(Clone)]
pub struct ReceiverController {
    inner: Arc<Mutex<ControllerInner>>,
    radar: RadarState,
    radio: RadioState,
    sdr_enabled: bool,
    tracking_type: &'static TrackingType,
    shutdown: watch::Sender<bool>,
}

impl ReceiverController {
    pub fn new(
        radar: RadarState,
        radio: RadioState,
        sdr_enabled: bool,
        initial_radio_config: RadioConfig,
    ) -> Self {
        let tracking_type = tracking::default_tracking_type();
        let (shutdown, _) = watch::channel(false);
        let radar_worker =
            sdr_enabled.then(|| worker::WorkerGuard::start(radar.clone(), tracking_type));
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
            tracking_type,
            shutdown,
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
            settings: self.radio.settings(),
            tracking: self.tracking_type,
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

    pub fn tracking_type(&self) -> &'static TrackingType {
        self.tracking_type
    }

    pub fn subscribe_shutdown(&self) -> watch::Receiver<bool> {
        self.shutdown.subscribe()
    }

    pub fn activate_radio(&self, config: RadioConfig) -> Result<ReceiverStatus, String> {
        validate_radio_config(&config)?;

        let mut inner = self.lock_inner();
        let previous_modulation = self.radio.config().modulation;
        self.radio.set_config(config);
        let mut settings = self.radio.settings();
        if config.modulation != previous_modulation {
            settings.bandwidth_hz = None;
        }
        if config.modulation == Modulation::Wfm {
            settings.noise_suppression = false;
        }
        validate_radio_settings(&settings, config.modulation)?;
        self.radio.set_settings(settings);

        if inner.mode == ReceiverMode::Radio {
            if let Some(worker) = &inner.radio_worker {
                worker.update(config, settings);
            }
            return Ok(self.status_for(ReceiverMode::Radio));
        }

        if self.sdr_enabled {
            if let Some(worker) = inner.radar_worker.take() {
                worker.stop();
            }
            inner.radio_worker = Some(RadioWorkerGuard::start(
                self.radio.clone(),
                config,
                settings,
            ));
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
        let mut settings = self.radio.settings();
        settings.bandwidth_hz = None;
        if modulation == Modulation::Wfm {
            settings.noise_suppression = false;
        }
        validate_radio_config(&config)?;
        validate_radio_settings(&settings, modulation)?;
        self.radio.set_config(config);
        self.radio.set_settings(settings);
        if let Some(worker) = &inner.radio_worker {
            worker.update(config, settings);
        }
        Ok(self.status_for(ReceiverMode::Radio))
    }

    pub fn set_settings(&self, settings: RadioSettings) -> Result<ReceiverStatus, String> {
        let inner = self.lock_inner();
        if inner.mode != ReceiverMode::Radio {
            return Err("switch to Radio mode before changing reception settings".to_owned());
        }

        let config = self.radio.config();
        validate_radio_settings(&settings, config.modulation)?;
        self.radio.set_settings(settings);
        if let Some(worker) = &inner.radio_worker {
            worker.update(config, settings);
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
            inner.radar_worker = Some(worker::WorkerGuard::start(
                self.radar.clone(),
                self.tracking_type,
            ));
        }
        inner.mode = ReceiverMode::Radar;

        Ok(self.status_for(ReceiverMode::Radar))
    }

    pub fn shutdown(&self) {
        self.shutdown.send_replace(true);
        let (radar_worker, radio_worker) = {
            let mut inner = self.lock_inner();
            (inner.radar_worker.take(), inner.radio_worker.take())
        };
        drop(radar_worker);
        drop(radio_worker);
    }
}
