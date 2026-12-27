use std::{
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard},
    time::{SystemTime, UNIX_EPOCH},
};

use crate::{
    flight::decoder::DecodedAdsb,
    flight::model::{
        ACTIVE_SECONDS, IDENTITY_CACHE_SECONDS, MIN_VISIBLE_MESSAGES, POSITION_RADIUS_DEGREES,
        POSITION_TRAIL_EPSILON, Plane, PlanesResponse, REFERENCE_LAT, REFERENCE_LON, StoredPlane,
        VISIBLE_SECONDS,
    },
};

#[derive(Clone, Default)]
pub struct FlightTracker {
    planes: Arc<Mutex<HashMap<String, StoredPlane>>>,
    identity_cache: Arc<Mutex<HashMap<String, CachedIdentity>>>,
}

#[derive(Clone, Debug, Default)]
struct CachedIdentity {
    callsign: Option<String>,
    squawk: Option<String>,
    last_seen: f64,
}

impl FlightTracker {
    pub fn new() -> Self {
        Self::default()
    }

    fn lock_planes(&self) -> MutexGuard<'_, HashMap<String, StoredPlane>> {
        self.planes
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn lock_identity_cache(&self) -> MutexGuard<'_, HashMap<String, CachedIdentity>> {
        self.identity_cache
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn record(&self, decoded: DecodedAdsb, now: f64) {
        let mut planes = self.lock_planes();
        let mut identity_cache = self.lock_identity_cache();
        identity_cache.retain(|_, identity| now - identity.last_seen <= IDENTITY_CACHE_SECONDS);
        if !decoded.address_verified
            && !identity_cache.contains_key(&decoded.icao)
            && !planes.contains_key(&decoded.icao)
        {
            return;
        }
        let cached_identity = identity_cache.get(&decoded.icao).cloned();

        let plane = planes.entry(decoded.icao.clone()).or_insert_with(|| {
            let mut plane = StoredPlane::new(decoded.icao.clone(), now);
            if let Some(identity) = cached_identity {
                plane.callsign = identity.callsign;
                plane.squawk = identity.squawk;
            }
            plane
        });

        plane.last_seen = now;
        plane.msgs += 1;

        if let Some(callsign) = decoded.callsign {
            plane.callsign = Some(callsign);
        }
        if let Some(altitude) = decoded.altitude {
            plane.altitude = Some(altitude);
        }
        if let Some(groundspeed) = decoded.groundspeed {
            plane.groundspeed = Some(groundspeed);
        }
        if let Some(track) = decoded.track {
            plane.track = Some(track);
        }
        if let Some(squawk) = decoded.squawk {
            plane.squawk = Some(squawk);
        }

        if let (Some(latitude), Some(longitude)) = (decoded.latitude, decoded.longitude) {
            // Ignore isolated position glitches that are implausibly far from the receiver.
            if (latitude - REFERENCE_LAT).abs() < POSITION_RADIUS_DEGREES
                && (longitude - REFERENCE_LON).abs() < POSITION_RADIUS_DEGREES
            {
                plane.latitude = Some(latitude);
                plane.longitude = Some(longitude);

                let should_append = match plane.trail.last() {
                    Some(last) => {
                        (last.0 - latitude).abs() > POSITION_TRAIL_EPSILON
                            || (last.1 - longitude).abs() > POSITION_TRAIL_EPSILON
                    }
                    None => true,
                };
                if should_append {
                    plane.trail.push((latitude, longitude, now));
                }
                plane.trail.retain(|point| now - point.2 <= VISIBLE_SECONDS);
            }
        }

        let identity = identity_cache.entry(decoded.icao.clone()).or_default();
        identity.last_seen = now;
        if let Some(callsign) = &plane.callsign {
            identity.callsign = Some(callsign.clone());
        }
        if let Some(squawk) = &plane.squawk {
            identity.squawk = Some(squawk.clone());
        }
    }

    pub fn prune_old_planes(&self) {
        let now = unix_seconds();
        let mut planes = self.lock_planes();
        let mut identity_cache = self.lock_identity_cache();
        planes.retain(|_, plane| now - plane.last_seen <= VISIBLE_SECONDS);
        identity_cache.retain(|_, identity| now - identity.last_seen <= IDENTITY_CACHE_SECONDS);
    }

    pub fn snapshot(&self) -> PlanesResponse {
        let now = unix_seconds();
        let mut planes = self.lock_planes();
        let mut identity_cache = self.lock_identity_cache();
        planes.retain(|_, plane| now - plane.last_seen <= VISIBLE_SECONDS);
        identity_cache.retain(|_, identity| now - identity.last_seen <= IDENTITY_CACHE_SECONDS);

        let mut snapshot: Vec<Plane> = planes
            .values()
            .filter(|plane| plane.msgs >= MIN_VISIBLE_MESSAGES)
            .map(|plane| Plane::from_stored(plane, now))
            .collect();
        snapshot.sort_by(|a, b| b.last_seen.total_cmp(&a.last_seen));

        PlanesResponse {
            count: snapshot.len(),
            active_secs: ACTIVE_SECONDS as u64,
            expiry_secs: VISIBLE_SECONDS as u64,
            identity_cache_secs: IDENTITY_CACHE_SECONDS as u64,
            planes: snapshot,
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

    fn contact(icao: &str) -> DecodedAdsb {
        DecodedAdsb {
            icao: icao.to_owned(),
            callsign: None,
            altitude: None,
            latitude: None,
            longitude: None,
            groundspeed: None,
            track: None,
            squawk: None,
            address_verified: true,
        }
    }

    #[test]
    fn hides_single_message_contacts_until_a_second_message_arrives() {
        let radar = FlightTracker::new();
        let now = unix_seconds();

        radar.record(contact("ABC123"), now);
        assert_eq!(radar.snapshot().count, 0);

        radar.record(contact("ABC123"), now + 1.0);
        let snapshot = radar.snapshot();
        assert_eq!(snapshot.count, 1);
        assert_eq!(snapshot.planes[0].msgs, 2);
        assert!(!snapshot.planes[0].stale);
    }

    #[test]
    fn marks_contacts_stale_after_eight_seconds_and_removes_after_sixty() {
        let radar = FlightTracker::new();
        let now = unix_seconds();

        radar.record(contact("ABC123"), now - 9.0);
        radar.record(contact("ABC123"), now - 9.0);
        let snapshot = radar.snapshot();
        assert_eq!(snapshot.count, 1);
        assert!(snapshot.planes[0].stale);

        radar.record(contact("ABC123"), now - 61.0);
        assert_eq!(radar.snapshot().count, 0);
    }

    #[test]
    fn restores_cached_callsign_and_squawk_after_reacquisition() {
        let radar = FlightTracker::new();
        let now = unix_seconds();
        let mut first = contact("ABC123");
        first.callsign = Some("TEST123".to_owned());
        first.squawk = Some("1200".to_owned());

        radar.record(first.clone(), now - 120.0);
        radar.record(first, now - 119.9);
        assert_eq!(radar.snapshot().count, 0);

        radar.record(contact("ABC123"), now);
        radar.record(contact("ABC123"), now + 0.1);
        let snapshot = radar.snapshot();
        assert_eq!(snapshot.count, 1);
        assert_eq!(snapshot.planes[0].callsign.as_deref(), Some("TEST123"));
        assert_eq!(snapshot.planes[0].squawk.as_deref(), Some("1200"));
    }

    #[test]
    fn ignores_unverified_mode_s_addresses_until_a_crc_protected_message_plants_them() {
        let radar = FlightTracker::new();
        let now = unix_seconds();
        let mut parity_only = contact("ABC123");
        parity_only.address_verified = false;
        parity_only.altitude = Some(12000);

        radar.record(parity_only.clone(), now);
        radar.record(parity_only.clone(), now + 0.1);
        assert_eq!(radar.snapshot().count, 0);

        radar.record(contact("ABC123"), now + 0.2);
        radar.record(parity_only, now + 0.3);
        let snapshot = radar.snapshot();
        assert_eq!(snapshot.count, 1);
        assert_eq!(snapshot.planes[0].altitude, Some(12000));
    }

    #[test]
    fn forgets_cached_identity_after_five_minutes() {
        let radar = FlightTracker::new();
        let now = unix_seconds();
        let mut old = contact("ABC123");
        old.callsign = Some("OLD123".to_owned());
        old.squawk = Some("1200".to_owned());

        radar.record(old.clone(), now - 360.0);
        radar.record(old, now - 359.9);
        assert_eq!(radar.snapshot().count, 0);

        radar.record(contact("ABC123"), now);
        radar.record(contact("ABC123"), now + 0.1);
        let snapshot = radar.snapshot();
        assert_eq!(snapshot.count, 1);
        assert_eq!(snapshot.planes[0].callsign, None);
        assert_eq!(snapshot.planes[0].squawk, None);
    }
}
