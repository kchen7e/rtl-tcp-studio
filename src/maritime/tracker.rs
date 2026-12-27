use std::{
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard},
    time::{SystemTime, UNIX_EPOCH},
};

use crate::maritime::model::{
    ACTIVE_SECONDS, StoredVessel, VISIBLE_SECONDS, Vessel, VesselUpdate, VesselsResponse,
};

#[derive(Clone, Default)]
pub struct VesselTracker {
    vessels: Arc<Mutex<HashMap<u32, StoredVessel>>>,
}

impl VesselTracker {
    pub fn new() -> Self {
        Self::default()
    }

    fn lock_vessels(&self) -> MutexGuard<'_, HashMap<u32, StoredVessel>> {
        self.vessels
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn record(&self, update: VesselUpdate, now: f64) {
        if update.mmsi == 0 {
            return;
        }

        let mmsi = update.mmsi;
        let kind = update.kind;
        let mut vessels = self.lock_vessels();
        let vessel = vessels
            .entry(mmsi)
            .or_insert_with(|| StoredVessel::new(mmsi, kind, now));
        vessel.apply(update, now);
    }

    pub fn prune_old_vessels(&self) {
        self.prune_at(unix_seconds());
    }

    fn prune_at(&self, now: f64) {
        let mut vessels = self.lock_vessels();
        vessels.retain(|_, vessel| now - vessel.last_seen <= VISIBLE_SECONDS);
    }

    pub fn snapshot(&self) -> VesselsResponse {
        self.snapshot_at(unix_seconds())
    }

    fn snapshot_at(&self, now: f64) -> VesselsResponse {
        let mut vessels = self.lock_vessels();
        vessels.retain(|_, vessel| now - vessel.last_seen <= VISIBLE_SECONDS);

        let mut snapshot: Vec<Vessel> = vessels
            .values()
            .map(|vessel| Vessel::from_stored(vessel, now))
            .collect();
        snapshot.sort_by(|a, b| {
            b.last_seen
                .total_cmp(&a.last_seen)
                .then_with(|| a.mmsi.cmp(&b.mmsi))
        });

        VesselsResponse {
            count: snapshot.len(),
            active_secs: ACTIVE_SECONDS as u64,
            expiry_secs: VISIBLE_SECONDS as u64,
            vessels: snapshot,
        }
    }
}

pub fn unix_seconds() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::maritime::model::ContactKind;

    fn update(mmsi: u32, name: Option<&str>, latitude: Option<f64>) -> VesselUpdate {
        VesselUpdate {
            mmsi,
            name: name.map(str::to_owned),
            latitude,
            longitude: latitude.map(|value| value + 1.0),
            ..Default::default()
        }
    }

    #[test]
    fn merges_dynamic_and_static_reports_for_one_mmsi() {
        let tracker = VesselTracker::new();
        let now = unix_seconds();

        let mut dynamic = update(477_553_000, None, Some(47.58));
        dynamic.speed_over_ground_knots = Some(12.4);
        dynamic.course_over_ground_degrees = Some(51.0);
        dynamic.navigation_status = Some("Under way using engine".to_owned());
        tracker.record(dynamic, now);

        let mut static_report = update(477_553_000, Some("MV Example"), None);
        static_report.callsign = Some("VR1234".to_owned());
        static_report.destination = Some("BRISBANE".to_owned());
        static_report.ship_type = Some("Cargo".to_owned());
        static_report.length_metres = Some(120);
        tracker.record(static_report, now + 1.0);

        let snapshot = tracker.snapshot_at(now + 1.0);
        assert_eq!(snapshot.count, 1);
        let vessel = &snapshot.vessels[0];
        assert_eq!(vessel.name.as_deref(), Some("MV Example"));
        assert_eq!(vessel.callsign.as_deref(), Some("VR1234"));
        assert_eq!(vessel.destination.as_deref(), Some("BRISBANE"));
        assert_eq!(vessel.ship_type.as_deref(), Some("Cargo"));
        assert_eq!(vessel.length_metres, Some(120));
        assert_eq!(vessel.speed_over_ground_knots, Some(12.4));
        assert_eq!(vessel.latitude, Some(47.58));
        assert_eq!(vessel.msgs, 2);
        assert!(!vessel.stale);
    }

    #[test]
    fn marks_vessels_stale_after_five_minutes_and_removes_after_thirty() {
        let tracker = VesselTracker::new();
        let now = unix_seconds();
        let old = now - 301.0;
        tracker.record(update(123_456_789, None, None), old);

        let snapshot = tracker.snapshot_at(now);
        assert_eq!(snapshot.count, 1);
        assert!(snapshot.vessels[0].stale);

        tracker.record(update(123_456_789, None, None), now - 1_801.0);
        assert_eq!(tracker.snapshot_at(now).count, 0);
    }

    #[test]
    fn keeps_aids_to_navigation_distinct_from_vessels() {
        let tracker = VesselTracker::new();
        let now = unix_seconds();
        let mut aid = update(993_692_016, Some("Fairway buoy"), Some(-27.5));
        aid.kind = ContactKind::AidToNavigation;
        aid.ship_type = Some("Beacon".to_owned());
        tracker.record(aid, now);

        let snapshot = tracker.snapshot_at(now);
        assert_eq!(snapshot.count, 1);
        assert_eq!(snapshot.vessels[0].kind, ContactKind::AidToNavigation);
        assert_eq!(snapshot.vessels[0].ship_type.as_deref(), Some("Beacon"));
    }
}
