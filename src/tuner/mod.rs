//! Exclusive ownership of the one tuner and switching between receiver modes/workers.

use std::sync::{Arc, Mutex, MutexGuard};

use serde::Serialize;
use tokio::sync::watch;
use tracing::{debug, info};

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
        Modulation, RADIO_SAMPLE_RATE, RadioConfig, RadioModuleState, RadioSettings, RadioState,
        RadioWorkerGuard, validate_radio_config, validate_radio_settings,
    },
    spectrum::{
        self, SpectrumConfig, SpectrumModuleState, SpectrumSettings, SpectrumState,
        SpectrumWorkerGuard, validate_spectrum_config, validate_spectrum_settings,
    },
};

mod events;
use events::ReceiverEvents;
pub use events::{ReceiverIssueReporter, ReceiverSnapshot};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum TunerMode {
    Radar,
    Maritime,
    Radio,
    Spectrum,
}

#[derive(Clone, Debug, Serialize)]
pub struct ReceiverModules {
    pub radio: RadioModuleState,
    pub spectrum: SpectrumModuleState,
}

#[derive(Clone, Debug, Serialize)]
pub struct TunerStatus {
    pub mode: TunerMode,
    pub radio: RadioConfig,
    pub settings: RadioSettings,
    pub modules: ReceiverModules,
    pub tracking: &'static TrackingType,
    pub sdr_enabled: bool,
}

struct ControllerInner {
    mode: TunerMode,
    flight_worker: Option<worker::WorkerGuard>,
    maritime_worker: Option<maritime_worker::WorkerGuard>,
    radio_worker: Option<RadioWorkerGuard>,
    spectrum_worker: Option<SpectrumWorkerGuard>,
    radio_module: RadioModuleState,
    spectrum_module: SpectrumModuleState,
}

#[derive(Clone)]
pub struct TunerController {
    inner: Arc<Mutex<ControllerInner>>,
    flight: FlightTracker,
    maritime: VesselTracker,
    radio: RadioState,
    spectrum: SpectrumState,
    rtl_session: RtlTcpSession,
    receiver_events: ReceiverEvents,
    sdr_enabled: bool,
    tracking_type: &'static TrackingType,
    shutdown: watch::Sender<bool>,
}

fn stop_active_worker(inner: &mut ControllerInner) {
    debug!(target: "rtl_adsb::tuner", "stopping active receiver worker");
    if let Some(worker) = inner.flight_worker.take() {
        worker.stop();
    }
    if let Some(worker) = inner.maritime_worker.take() {
        worker.stop();
    }
    if let Some(worker) = inner.radio_worker.take() {
        worker.stop();
    }
    if let Some(worker) = inner.spectrum_worker.take() {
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
    debug!(
        target: "rtl_adsb::tuner",
        sample_rate_hz,
        gain_tenths_db = ?gain_tenths_db,
        frequency_hz,
        "configuring rtl_tcp session"
    );
    session.ensure_started()?;
    session.unsubscribe();
    session.configure(sample_rate_hz, gain_tenths_db, frequency_hz)?;
    debug!(target: "rtl_adsb::tuner", "subscribing active worker to sample stream");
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
        if sdr_enabled {
            radio.set_config(initial_radio_config);
        }
        let radio_module = RadioModuleState {
            config: radio.config(),
            settings: radio.settings(),
        };
        let spectrum_state = SpectrumState::new();
        let spectrum_module = SpectrumModuleState {
            config: spectrum::DEFAULT_CONFIG,
            settings: spectrum::DEFAULT_SETTINGS,
        };
        let initial_status = TunerStatus {
            mode: TunerMode::Radar,
            radio: radio.config(),
            settings: radio.settings(),
            modules: ReceiverModules {
                radio: radio_module,
                spectrum: spectrum_module,
            },
            tracking: tracking_type,
            sdr_enabled,
        };
        let receiver_events = ReceiverEvents::new(initial_status);
        let reporter = receiver_events.reporter();
        let flight_worker = if sdr_enabled {
            match tracking_tuning(tracking_type).and_then(|(sample_rate, gain, frequency)| {
                subscribe_tuning(&rtl_session, sample_rate, gain, frequency)
            }) {
                Ok(samples) => Some(worker::WorkerGuard::start(
                    radar.clone(),
                    tracking_type,
                    samples,
                    reporter.clone(),
                )),
                Err(error) => {
                    reporter.error("rtl_tcp", error);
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
            spectrum_worker: None,
            radio_module,
            spectrum_module,
        };

        info!(
            target: "rtl_adsb::tuner",
            mode = "radar",
            sdr_enabled,
            frequency_hz = ?tracking_type.frequency_hz,
            sample_rate_hz = ?tracking_type.sample_rate_hz,
            "initial receiver profile"
        );

        Self {
            inner: Arc::new(Mutex::new(inner)),
            flight: radar,
            maritime,
            radio,
            spectrum: spectrum_state,
            rtl_session,
            receiver_events,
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

    fn status_for(&self, inner: &ControllerInner) -> TunerStatus {
        TunerStatus {
            mode: inner.mode,
            radio: self.radio.config(),
            settings: self.radio.settings(),
            modules: ReceiverModules {
                radio: inner.radio_module,
                spectrum: inner.spectrum_module,
            },
            tracking: self.tracking_type,
            sdr_enabled: self.sdr_enabled,
        }
    }

    pub fn status(&self) -> TunerStatus {
        let inner = self.lock_inner();
        self.status_for(&inner)
    }

    fn active_worker_running(inner: &ControllerInner) -> bool {
        match inner.mode {
            TunerMode::Radar => inner
                .flight_worker
                .as_ref()
                .is_some_and(worker::WorkerGuard::is_running),
            TunerMode::Maritime => inner
                .maritime_worker
                .as_ref()
                .is_some_and(maritime_worker::WorkerGuard::is_running),
            TunerMode::Radio => inner
                .radio_worker
                .as_ref()
                .is_some_and(RadioWorkerGuard::is_running),
            TunerMode::Spectrum => inner
                .spectrum_worker
                .as_ref()
                .is_some_and(SpectrumWorkerGuard::is_running),
        }
    }

    fn active_receiver_healthy(&self, inner: &ControllerInner) -> bool {
        !self.sdr_enabled || (Self::active_worker_running(inner) && self.rtl_session.is_healthy())
    }

    fn start_worker_for_active_mode(&self, inner: &mut ControllerInner) -> Result<(), String> {
        if !self.sdr_enabled {
            stop_active_worker(inner);
            return Ok(());
        }

        self.rtl_session.ensure_started()?;
        stop_active_worker(inner);

        match inner.mode {
            TunerMode::Radar => {
                let (sample_rate, gain, frequency) = tracking_tuning(self.tracking_type)?;
                let samples = subscribe_tuning(&self.rtl_session, sample_rate, gain, frequency)?;
                inner.flight_worker = Some(worker::WorkerGuard::start(
                    self.flight.clone(),
                    self.tracking_type,
                    samples,
                    self.receiver_events.reporter(),
                ));
            }
            TunerMode::Maritime => {
                let samples = subscribe_tuning(
                    &self.rtl_session,
                    AIS_SAMPLE_RATE_HZ,
                    None,
                    AIS_CENTRE_FREQUENCY_HZ as u32,
                )?;
                inner.maritime_worker = Some(maritime_worker::WorkerGuard::start(
                    self.maritime.clone(),
                    samples,
                    self.receiver_events.reporter(),
                ));
            }
            TunerMode::Radio => {
                let module = inner.radio_module;
                self.radio.set_config(module.config);
                self.radio.set_settings(module.settings);
                let samples = subscribe_tuning(
                    &self.rtl_session,
                    RADIO_SAMPLE_RATE,
                    module.settings.gain_tenths_db,
                    module.config.frequency_hz as u32,
                )?;
                inner.radio_worker = Some(RadioWorkerGuard::start(
                    self.radio.clone(),
                    module.config,
                    module.settings,
                    samples,
                    self.rtl_session.clone(),
                    self.receiver_events.reporter(),
                ));
            }
            TunerMode::Spectrum => {
                let module = inner.spectrum_module;
                let samples = subscribe_tuning(
                    &self.rtl_session,
                    spectrum::SAMPLE_RATE_HZ,
                    module.settings.gain_tenths_db,
                    module.config.frequency_hz as u32,
                )?;
                inner.spectrum_worker = Some(SpectrumWorkerGuard::start(
                    self.spectrum.clone(),
                    module.config,
                    module.settings,
                    samples,
                    self.rtl_session.clone(),
                    self.receiver_events.reporter(),
                ));
            }
        }

        Ok(())
    }

    fn recover_active_worker(&self, inner: &mut ControllerInner) -> Result<(), String> {
        if self.active_receiver_healthy(inner) {
            return Ok(());
        }

        let result = self.start_worker_for_active_mode(inner);
        if let Err(error) = &result {
            self.receiver_events
                .reporter()
                .error("rtl_tcp", error.clone());
        }
        result
    }

    pub fn retry_hardware(&self) -> Result<TunerStatus, String> {
        let mut inner = self.lock_inner();
        if self.sdr_enabled
            && let Err(error) = self.start_worker_for_active_mode(&mut inner)
        {
            self.receiver_events
                .reporter()
                .error("rtl_tcp", error.clone());
            return Err(error);
        }

        let status = self.status_for(&inner);
        self.receiver_events.publish_success(status.clone());
        Ok(status)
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

    pub fn subscribe_spectrum(
        &self,
    ) -> tokio::sync::broadcast::Receiver<Arc<spectrum::SpectrumFrame>> {
        self.spectrum.subscribe()
    }

    pub fn tracking_type(&self) -> &'static TrackingType {
        self.tracking_type
    }

    pub fn subscribe_shutdown(&self) -> watch::Receiver<bool> {
        self.shutdown.subscribe()
    }

    pub fn subscribe_receiver_events(&self) -> watch::Receiver<ReceiverSnapshot> {
        self.receiver_events.subscribe()
    }

    #[cfg(test)]
    pub(crate) fn issue_reporter(&self) -> ReceiverIssueReporter {
        self.receiver_events.reporter()
    }

    pub fn activate_radio(&self, config: RadioConfig) -> Result<TunerStatus, String> {
        validate_radio_config(&config)?;
        debug!(
            target: "rtl_adsb::tuner",
            frequency_hz = config.frequency_hz,
            modulation = ?config.modulation,
            "activating radio profile"
        );

        let mut inner = self.lock_inner();
        let mut module = inner.radio_module;
        let mut settings = module.settings;
        if config.modulation != module.config.modulation {
            settings.bandwidth_hz = None;
        }
        if config.modulation == Modulation::Wfm {
            settings.noise_suppression = false;
        }
        validate_radio_settings(&settings, config.modulation)?;
        module.config = config;
        module.settings = settings;
        inner.radio_module = module;

        if inner.mode != TunerMode::Radio && self.sdr_enabled {
            self.rtl_session.ensure_started()?;
        }

        self.radio.set_config(config);
        self.radio.set_settings(settings);

        if inner.mode == TunerMode::Radio {
            self.recover_active_worker(&mut inner)?;
            let status = self.status_for(&inner);
            self.receiver_events.publish_success(status.clone());
            debug!(
                target: "rtl_adsb::tuner",
                frequency_hz = config.frequency_hz,
                modulation = ?config.modulation,
                "updating active radio worker"
            );
            if let Some(worker) = &inner.radio_worker {
                worker.update(config, settings);
            }
            return Ok(status);
        }

        let samples = if self.sdr_enabled {
            stop_active_worker(&mut inner);
            Some(subscribe_tuning(
                &self.rtl_session,
                RADIO_SAMPLE_RATE,
                settings.gain_tenths_db,
                config.frequency_hz as u32,
            )?)
        } else {
            None
        };
        inner.mode = TunerMode::Radio;
        let status = self.status_for(&inner);
        self.receiver_events.publish_success(status.clone());
        if let Some(samples) = samples {
            inner.radio_worker = Some(RadioWorkerGuard::start(
                self.radio.clone(),
                config,
                settings,
                samples,
                self.rtl_session.clone(),
                self.receiver_events.reporter(),
            ));
        }

        Ok(status)
    }

    pub fn activate_spectrum(&self, config: SpectrumConfig) -> Result<TunerStatus, String> {
        validate_spectrum_config(&config)?;
        debug!(
            target: "rtl_adsb::tuner",
            frequency_hz = config.frequency_hz,
            "activating spectrum profile"
        );

        let mut inner = self.lock_inner();
        let mut module = inner.spectrum_module;
        validate_spectrum_settings(&module.settings)?;
        module.config = config;
        inner.spectrum_module = module;

        if inner.mode != TunerMode::Spectrum && self.sdr_enabled {
            self.rtl_session.ensure_started()?;
        }

        if inner.mode == TunerMode::Spectrum {
            self.recover_active_worker(&mut inner)?;
            let status = self.status_for(&inner);
            self.receiver_events.publish_success(status.clone());
            debug!(
                target: "rtl_adsb::tuner",
                frequency_hz = config.frequency_hz,
                "updating active spectrum worker"
            );
            if let Some(worker) = &inner.spectrum_worker {
                worker.update(config, module.settings);
            }
            return Ok(status);
        }

        let samples = if self.sdr_enabled {
            stop_active_worker(&mut inner);
            Some(subscribe_tuning(
                &self.rtl_session,
                spectrum::SAMPLE_RATE_HZ,
                module.settings.gain_tenths_db,
                config.frequency_hz as u32,
            )?)
        } else {
            None
        };
        inner.mode = TunerMode::Spectrum;
        let status = self.status_for(&inner);
        self.receiver_events.publish_success(status.clone());
        if let Some(samples) = samples {
            inner.spectrum_worker = Some(SpectrumWorkerGuard::start(
                self.spectrum.clone(),
                config,
                module.settings,
                samples,
                self.rtl_session.clone(),
                self.receiver_events.reporter(),
            ));
        }

        Ok(status)
    }

    pub fn set_modulation(&self, modulation: Modulation) -> Result<TunerStatus, String> {
        let mut inner = self.lock_inner();
        if inner.mode != TunerMode::Radio {
            return Err("switch to Radio mode before changing modulation".to_owned());
        }
        let mut module = inner.radio_module;
        if module.config.modulation == modulation {
            return Ok(self.status_for(&inner));
        }
        debug!(
            target: "rtl_adsb::tuner",
            modulation = ?modulation,
            "changing radio modulation"
        );
        module.config.modulation = modulation;
        module.settings.bandwidth_hz = None;
        if modulation == Modulation::Wfm {
            module.settings.noise_suppression = false;
        }
        validate_radio_config(&module.config)?;
        validate_radio_settings(&module.settings, modulation)?;
        inner.radio_module = module;
        self.radio.set_config(module.config);
        self.radio.set_settings(module.settings);
        let status = self.status_for(&inner);
        self.receiver_events.publish_success(status.clone());
        if let Some(worker) = &inner.radio_worker {
            worker.update(module.config, module.settings);
        }
        Ok(status)
    }

    pub fn set_settings(&self, settings: RadioSettings) -> Result<TunerStatus, String> {
        let mut inner = self.lock_inner();
        if inner.mode != TunerMode::Radio {
            return Err("switch to Radio mode before changing reception settings".to_owned());
        }
        let mut module = inner.radio_module;
        validate_radio_settings(&settings, module.config.modulation)?;
        debug!(
            target: "rtl_adsb::tuner",
            gain_tenths_db = ?settings.gain_tenths_db,
            squelch_db = ?settings.squelch_db,
            bandwidth_hz = ?settings.bandwidth_hz,
            deemphasis_us = ?settings.deemphasis_us,
            noise_suppression = settings.noise_suppression,
            "changing radio reception settings"
        );
        module.settings = settings;
        inner.radio_module = module;
        self.radio.set_settings(settings);
        let status = self.status_for(&inner);
        self.receiver_events.publish_success(status.clone());
        if let Some(worker) = &inner.radio_worker {
            worker.update(module.config, settings);
        }
        Ok(status)
    }

    pub fn set_spectrum_settings(&self, settings: SpectrumSettings) -> Result<TunerStatus, String> {
        let mut inner = self.lock_inner();
        if inner.mode != TunerMode::Spectrum {
            return Err("switch to Spectrum mode before changing spectrum settings".to_owned());
        }
        validate_spectrum_settings(&settings)?;
        debug!(
            target: "rtl_adsb::tuner",
            gain_tenths_db = ?settings.gain_tenths_db,
            "changing spectrum reception settings"
        );
        let mut module = inner.spectrum_module;
        module.settings = settings;
        inner.spectrum_module = module;
        let status = self.status_for(&inner);
        self.receiver_events.publish_success(status.clone());
        if let Some(worker) = &inner.spectrum_worker {
            worker.update(module.config, settings);
        }
        Ok(status)
    }

    pub fn activate_flight(&self) -> Result<TunerStatus, String> {
        let mut inner = self.lock_inner();
        if inner.mode == TunerMode::Radar {
            self.recover_active_worker(&mut inner)?;
            let status = self.status_for(&inner);
            self.receiver_events.publish_success(status.clone());
            return Ok(status);
        }
        debug!(target: "rtl_adsb::tuner", "activating flight profile");

        let (sample_rate, gain, frequency) = tracking_tuning(self.tracking_type)?;
        let samples = if self.sdr_enabled {
            self.rtl_session.ensure_started()?;
            stop_active_worker(&mut inner);
            Some(subscribe_tuning(
                &self.rtl_session,
                sample_rate,
                gain,
                frequency,
            )?)
        } else {
            None
        };
        inner.mode = TunerMode::Radar;
        let status = self.status_for(&inner);
        self.receiver_events.publish_success(status.clone());
        if let Some(samples) = samples {
            inner.flight_worker = Some(worker::WorkerGuard::start(
                self.flight.clone(),
                self.tracking_type,
                samples,
                self.receiver_events.reporter(),
            ));
        }

        Ok(status)
    }

    pub fn activate_maritime(&self) -> Result<TunerStatus, String> {
        let mut inner = self.lock_inner();
        if inner.mode == TunerMode::Maritime {
            self.recover_active_worker(&mut inner)?;
            let status = self.status_for(&inner);
            self.receiver_events.publish_success(status.clone());
            return Ok(status);
        }
        debug!(target: "rtl_adsb::tuner", "activating maritime profile");

        let samples = if self.sdr_enabled {
            self.rtl_session.ensure_started()?;
            stop_active_worker(&mut inner);
            Some(subscribe_tuning(
                &self.rtl_session,
                AIS_SAMPLE_RATE_HZ,
                None,
                AIS_CENTRE_FREQUENCY_HZ as u32,
            )?)
        } else {
            None
        };
        inner.mode = TunerMode::Maritime;
        let status = self.status_for(&inner);
        self.receiver_events.publish_success(status.clone());
        if let Some(samples) = samples {
            inner.maritime_worker = Some(maritime_worker::WorkerGuard::start(
                self.maritime.clone(),
                samples,
                self.receiver_events.reporter(),
            ));
        }

        Ok(status)
    }

    pub fn shutdown(&self) {
        info!(target: "rtl_adsb::tuner", "shutting down receiver");
        self.shutdown.send_replace(true);
        let (flight_worker, maritime_worker, radio_worker, spectrum_worker) = {
            let mut inner = self.lock_inner();
            (
                inner.flight_worker.take(),
                inner.maritime_worker.take(),
                inner.radio_worker.take(),
                inner.spectrum_worker.take(),
            )
        };
        drop(flight_worker);
        drop(maritime_worker);
        drop(radio_worker);
        drop(spectrum_worker);
        self.rtl_session.stop();
    }
}
