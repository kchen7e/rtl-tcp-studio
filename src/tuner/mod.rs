//! Exclusive ownership of the one tuner and switching between receiver modes/workers.

use std::sync::{Arc, Mutex, MutexGuard};

use serde::Serialize;
use tokio::sync::watch;

use crate::{
    flight::{
        tracker::FlightTracker,
        tracking::{self, TrackingType},
        worker,
    },
    hardware::rtl_tcp::RtlTcpSupervisor,
    maritime::{tracker::VesselTracker, worker as maritime_worker},
    radio::{
        Modulation, RadioConfig, RadioSettings, RadioState, RadioWorkerGuard,
        validate_radio_config, validate_radio_settings,
    },
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum TunerMode {
    Radar,
    Maritime,
    Radio,
}

#[derive(Clone, Debug, Serialize)]
pub struct TunerStatus {
    pub mode: TunerMode,
    pub radio: RadioConfig,
    pub settings: RadioSettings,
    pub tracking: &'static TrackingType,
    pub sdr_enabled: bool,
}

struct ControllerInner {
    mode: TunerMode,
    flight_worker: Option<worker::WorkerGuard>,
    maritime_worker: Option<maritime_worker::WorkerGuard>,
    radio_worker: Option<RadioWorkerGuard>,
}

#[derive(Clone)]
pub struct TunerController {
    inner: Arc<Mutex<ControllerInner>>,
    flight: FlightTracker,
    maritime: VesselTracker,
    radio: RadioState,
    rtl_supervisor: RtlTcpSupervisor,
    sdr_enabled: bool,
    tracking_type: &'static TrackingType,
    shutdown: watch::Sender<bool>,
}

impl TunerController {
    pub fn new(
        radar: FlightTracker,
        radio: RadioState,
        sdr_enabled: bool,
        initial_radio_config: RadioConfig,
    ) -> Self {
        let tracking_type = tracking::default_tracking_type();
        let (shutdown, _) = watch::channel(false);
        let maritime = VesselTracker::new();
        let rtl_supervisor = RtlTcpSupervisor::new();
        let flight_worker = sdr_enabled.then(|| {
            worker::WorkerGuard::start(radar.clone(), tracking_type, rtl_supervisor.clone())
        });
        let inner = ControllerInner {
            mode: TunerMode::Radar,
            flight_worker,
            maritime_worker: None,
            radio_worker: None,
        };

        if sdr_enabled {
            radio.set_config(initial_radio_config);
        }

        Self {
            inner: Arc::new(Mutex::new(inner)),
            flight: radar,
            maritime,
            radio,
            rtl_supervisor,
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

    fn status_for(&self, mode: TunerMode) -> TunerStatus {
        TunerStatus {
            mode,
            radio: self.radio.config(),
            settings: self.radio.settings(),
            tracking: self.tracking_type,
            sdr_enabled: self.sdr_enabled,
        }
    }

    pub fn status(&self) -> TunerStatus {
        let inner = self.lock_inner();
        self.status_for(inner.mode)
    }

    pub fn flight(&self) -> FlightTracker {
        self.flight.clone()
    }

    pub fn maritime(&self) -> VesselTracker {
        self.maritime.clone()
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

    pub fn activate_radio(&self, config: RadioConfig) -> Result<TunerStatus, String> {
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

        if inner.mode == TunerMode::Radio {
            if let Some(worker) = &inner.radio_worker {
                worker.update(config, settings);
            }
            return Ok(self.status_for(TunerMode::Radio));
        }

        if self.sdr_enabled {
            if let Some(worker) = inner.flight_worker.take() {
                worker.stop();
            }
            if let Some(worker) = inner.maritime_worker.take() {
                worker.stop();
            }
            if let Some(worker) = inner.radio_worker.take() {
                worker.stop();
            }
            inner.radio_worker = Some(RadioWorkerGuard::start(
                self.radio.clone(),
                config,
                settings,
                self.rtl_supervisor.clone(),
            ));
        }
        inner.mode = TunerMode::Radio;

        Ok(self.status_for(TunerMode::Radio))
    }

    pub fn set_modulation(&self, modulation: Modulation) -> Result<TunerStatus, String> {
        let inner = self.lock_inner();
        if inner.mode != TunerMode::Radio {
            return Err("switch to Radio mode before changing modulation".to_owned());
        }

        let mut config = self.radio.config();
        if config.modulation == modulation {
            return Ok(self.status_for(TunerMode::Radio));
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
        Ok(self.status_for(TunerMode::Radio))
    }

    pub fn set_settings(&self, settings: RadioSettings) -> Result<TunerStatus, String> {
        let inner = self.lock_inner();
        if inner.mode != TunerMode::Radio {
            return Err("switch to Radio mode before changing reception settings".to_owned());
        }

        let config = self.radio.config();
        validate_radio_settings(&settings, config.modulation)?;
        self.radio.set_settings(settings);
        if let Some(worker) = &inner.radio_worker {
            worker.update(config, settings);
        }
        Ok(self.status_for(TunerMode::Radio))
    }

    pub fn activate_flight(&self) -> Result<TunerStatus, String> {
        let mut inner = self.lock_inner();
        if inner.mode == TunerMode::Radar {
            return Ok(self.status_for(TunerMode::Radar));
        }

        if self.sdr_enabled {
            if let Some(worker) = inner.radio_worker.take() {
                worker.stop();
            }
            if let Some(worker) = inner.maritime_worker.take() {
                worker.stop();
            }
            if let Some(worker) = inner.flight_worker.take() {
                worker.stop();
            }
            inner.flight_worker = Some(worker::WorkerGuard::start(
                self.flight.clone(),
                self.tracking_type,
                self.rtl_supervisor.clone(),
            ));
        }
        inner.mode = TunerMode::Radar;

        Ok(self.status_for(TunerMode::Radar))
    }

    pub fn activate_maritime(&self) -> Result<TunerStatus, String> {
        let mut inner = self.lock_inner();
        if inner.mode == TunerMode::Maritime {
            return Ok(self.status_for(TunerMode::Maritime));
        }

        if self.sdr_enabled {
            if let Some(worker) = inner.radio_worker.take() {
                worker.stop();
            }
            if let Some(worker) = inner.flight_worker.take() {
                worker.stop();
            }
            if let Some(worker) = inner.maritime_worker.take() {
                worker.stop();
            }
            inner.maritime_worker = Some(maritime_worker::WorkerGuard::start(
                self.maritime.clone(),
                self.rtl_supervisor.clone(),
            ));
        }
        inner.mode = TunerMode::Maritime;

        Ok(self.status_for(TunerMode::Maritime))
    }

    pub fn shutdown(&self) {
        self.shutdown.send_replace(true);
        let (flight_worker, maritime_worker, radio_worker) = {
            let mut inner = self.lock_inner();
            (
                inner.flight_worker.take(),
                inner.maritime_worker.take(),
                inner.radio_worker.take(),
            )
        };
        drop(flight_worker);
        drop(maritime_worker);
        drop(radio_worker);
        self.rtl_supervisor.stop();
    }
}
