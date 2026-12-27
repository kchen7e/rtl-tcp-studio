use std::{
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard},
    time::{SystemTime, UNIX_EPOCH},
};

use crate::{
    decoder::DecodedAdsb,
    model::{
        MIN_VISIBLE_MESSAGES, POSITION_RADIUS_DEGREES, POSITION_TRAIL_EPSILON, Plane,
        PlanesResponse, REFERENCE_LAT, REFERENCE_LON, StoredPlane, WINDOW_MINUTES, WINDOW_SECONDS,
    },
};

#[derive(Clone, Default)]
pub struct RadarState {
    planes: Arc<Mutex<HashMap<String, StoredPlane>>>,
}

impl RadarState {
    pub fn new() -> Self {
        Self::default()
    }

    fn lock_planes(&self) -> MutexGuard<'_, HashMap<String, StoredPlane>> {
        self.planes
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn record(&self, decoded: DecodedAdsb, now: f64) {
        let mut planes = self.lock_planes();
        let plane = planes
            .entry(decoded.icao.clone())
            .or_insert_with(|| StoredPlane::new(decoded.icao.clone(), now));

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
                plane.trail.retain(|point| now - point.2 <= WINDOW_SECONDS);
            }
        }
    }

    pub fn prune_old_planes(&self) {
        let now = unix_seconds();
        self.lock_planes()
            .retain(|_, plane| now - plane.last_seen <= WINDOW_SECONDS);
    }

    pub fn snapshot(&self) -> PlanesResponse {
        let now = unix_seconds();
        let mut planes = self.lock_planes();
        planes.retain(|_, plane| now - plane.last_seen <= WINDOW_SECONDS);

        let mut snapshot: Vec<Plane> = planes
            .values()
            .filter(|plane| plane.msgs >= MIN_VISIBLE_MESSAGES)
            .map(|plane| Plane::from_stored(plane, now))
            .collect();
        snapshot.sort_by(|a, b| b.last_seen.total_cmp(&a.last_seen));

        PlanesResponse {
            count: snapshot.len(),
            window_mins: WINDOW_MINUTES,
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
        }
    }

    #[test]
    fn hides_single_message_contacts_until_a_second_message_arrives() {
        let radar = RadarState::new();
        let now = unix_seconds();

        radar.record(contact("ABC123"), now);
        assert_eq!(radar.snapshot().count, 0);

        radar.record(contact("ABC123"), now + 1.0);
        let snapshot = radar.snapshot();
        assert_eq!(snapshot.count, 1);
        assert_eq!(snapshot.planes[0].msgs, 2);
    }
}
