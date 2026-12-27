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
    hardware::rtl_tcp::{RtlTcpSession, SampleStream},
    maritime::{
        model::{AIS_CENTRE_FREQUENCY_HZ, AIS_SAMPLE_RATE_HZ},
        tracker::VesselTracker,
        worker as maritime_worker,
    },
    radio::{
        Modulation, RADIO_SAMPLE_RATE, RadioConfig, RadioSettings, RadioState, RadioWorkerGuard,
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
    rtl_session: RtlTcpSession,
    sdr_enabled: bool,
    tracking_type: &'static TrackingType,
    shutdown: watch::Sender<bool>,
}

fn stop_active_worker(inner: &mut ControllerInner) {
    if let Some(worker) = inner.flight_worker.take() {
        worker.stop();
    }
    if let Some(worker) = inner.maritime_worker.take() {
        worker.stop();
    }
    if let Some(worker) = inner.radio_worker.take() {
        worker.stop();
    }
}

fn tracking_tuning(
    tracking_type: &'static TrackingType,
) -> Result<(u32, Option<u16>, u32), String> {
    let sample_rate_hz = tracking_type
        .sample_rate_hz
        .ok_or_else(|| format!("{} has no sample rate configured", tracking_type.name))?;
    let frequency_hz = tracking_type
        .frequency_hz
        .ok_or_else(|| format!("{} has no frequency configured", tracking_type.name))?;
    let frequency_hz = u32::try_from(frequency_hz)
        .map_err(|_| format!("{} frequency is out of range", tracking_type.name))?;

    Ok((
        sample_rate_hz,
        tracking_type.manual_gain_tenths_db,
        frequency_hz,
    ))
}

fn subscribe_tuning(
    session: &RtlTcpSession,
    sample_rate_hz: u32,
    gain_tenths_db: Option<u16>,
    frequency_hz: u32,
) -> Result<SampleStream, String> {
    session.ensure_started()?;
    session.unsubscribe();
    session.configure(sample_rate_hz, gain_tenths_db, frequency_hz)?;
    session.subscribe()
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
        let rtl_session = RtlTcpSession::new();
        let flight_worker = if sdr_enabled {
            match tracking_tuning(tracking_type).and_then(|(sample_rate, gain, frequency)| {
                subscribe_tuning(&rtl_session, sample_rate, gain, frequency)
            }) {
                Ok(samples) => Some(worker::WorkerGuard::start(
                    radar.clone(),
                    tracking_type,
                    samples,
                )),
                Err(error) => {
                    eprintln!("SDR worker stopped: {error}");
                    None
                }
            }
        } else {
            None
        };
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
            rtl_session,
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
        let mut settings = self.radio.settings();
        if config.modulation != previous_modulation {
            settings.bandwidth_hz = None;
        }
        if config.modulation == Modulation::Wfm {
            settings.noise_suppression = false;
        }
        validate_radio_settings(&settings, config.modulation)?;

        if inner.mode != TunerMode::Radio && self.sdr_enabled {
            self.rtl_session.ensure_started()?;
        }

        self.radio.set_config(config);
        self.radio.set_settings(settings);

        if inner.mode == TunerMode::Radio {
            if let Some(worker) = &inner.radio_worker {
                worker.update(config, settings);
            }
            return Ok(self.status_for(TunerMode::Radio));
        }

        if self.sdr_enabled {
            stop_active_worker(&mut inner);
            let samples = subscribe_tuning(
                &self.rtl_session,
                RADIO_SAMPLE_RATE,
                settings.gain_tenths_db,
                config.frequency_hz as u32,
            )?;
            inner.radio_worker = Some(RadioWorkerGuard::start(
                self.radio.clone(),
                config,
                settings,
                samples,
                self.rtl_session.clone(),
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

        let (sample_rate, gain, frequency) = tracking_tuning(self.tracking_type)?;
        if self.sdr_enabled {
            self.rtl_session.ensure_started()?;
            stop_active_worker(&mut inner);
            let samples = subscribe_tuning(&self.rtl_session, sample_rate, gain, frequency)?;
            inner.flight_worker = Some(worker::WorkerGuard::start(
                self.flight.clone(),
                self.tracking_type,
                samples,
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
            self.rtl_session.ensure_started()?;
            stop_active_worker(&mut inner);
            let samples = subscribe_tuning(
                &self.rtl_session,
                AIS_SAMPLE_RATE_HZ,
                None,
                AIS_CENTRE_FREQUENCY_HZ as u32,
            )?;
            inner.maritime_worker = Some(maritime_worker::WorkerGuard::start(
                self.maritime.clone(),
                samples,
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
        self.rtl_session.stop();
    }
}
