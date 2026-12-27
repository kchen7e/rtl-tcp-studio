//! Frequency catalogue: DTOs, SQLite store, source importers and refresh service.

mod geography;
mod model;
mod service;
mod sources;
mod store;

pub use model::{CatalogueQuery, CatalogueRefreshReport, CatalogueResponse};
pub use service::CatalogueState;

#[cfg(test)]
mod tests {
    use super::geography::*;
    use super::sources::*;
    use super::store::*;
    use chrono::NaiveDate;

    use super::*;

    const EIBI_FIXTURE: &str = "\
kHz:75;Time(UTC):93;Days:59;ITU:49;Station:201;Lng:49;Target:62;Remarks:135;P:35;Start:60;Stop:60;\n\
612;1700-1730;Mo-Fr;D;Test World Service;E;Eu;gr;1;;\n\
7000;0000-2400;;CHN;China Radio Int.;M;Glo;bj;1;;\n\
6120;0000-0100;;ISR;Excluded test;E;Glo;x;1;;\n\
40;0000-2400;;J;JJY; -TS;FE;ty;90;;\n\
9000;0000-2400;;F;Digital test;-HF;Eu;x;1;;\n";

    const COUNTRIES_FIXTURE: &str = "\
id,code,name,continent,wikipedia_link,keywords\n\
1,AU,Australia,OC,,\n\
2,NZ,New Zealand,OC,,\n";

    const AIRPORTS_FIXTURE: &str = "\
id,ident,type,name,latitude_deg,longitude_deg,elevation_ft,continent,iso_country,iso_region,municipality,scheduled_service,icao_code,iata_code,gps_code,local_code,home_link,wikipedia_link,keywords\n\
10,BNE,large_airport,Brisbane Airport,-27.38,153.12,13,OC,AU,AU-QLD,Brisbane,yes,BNE,BNE,BNE,BNE,,\n\
20,NZAA,large_airport,Auckland Airport,-37.0,174.8,23,OC,NZ,NZ-AUK,Auckland,yes,NZAA,AKL,NZAA,,,\n";

    const FREQUENCIES_FIXTURE: &str = "\
id,airport_ref,airport_ident,type,description,frequency_mhz\n\
1,10,BNE,TWR,Brisbane Tower,120.5\n\
2,20,NZAA,ATIS,Auckland ATIS,128.7\n\
3,999,MISSING,UNIC,Unknown,123.45\n";

    fn fixture_state() -> CatalogueState {
        let state = CatalogueState::open_in_memory().unwrap();
        let entries = parse_eibi_schedule(EIBI_FIXTURE).unwrap();
        let airport_entries =
            parse_airport_entries(COUNTRIES_FIXTURE, AIRPORTS_FIXTURE, FREQUENCIES_FIXTURE)
                .unwrap();
        let mut connection = state.lock_connection();
        store_source(
            &mut connection,
            EIBI_SOURCE_ID,
            EIBI_SOURCE_LABEL,
            "fixture",
            "2026-12-26T00:00:00Z",
            &entries,
        )
        .unwrap();
        store_source(
            &mut connection,
            AIRPORTS_SOURCE_ID,
            AIRPORTS_SOURCE_LABEL,
            "fixture",
            "2026-12-26T00:00:00Z",
            &airport_entries,
        )
        .unwrap();
        drop(connection);
        state
    }

    #[test]
    fn parses_and_filters_eibi_rows() {
        let entries = parse_eibi_schedule(EIBI_FIXTURE).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].title, "Test World Service");
        assert_eq!(entries[0].region, "europe");
        assert_eq!(entries[0].frequency_hz, 612_000);
        assert_eq!(entries[1].region, "global");
        assert_eq!(entries[1].country, "China");
    }

    #[test]
    fn parses_airports_with_country_and_region() {
        let entries =
            parse_airport_entries(COUNTRIES_FIXTURE, AIRPORTS_FIXTURE, FREQUENCIES_FIXTURE)
                .unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].country, "Australia");
        assert_eq!(entries[0].region, "oceania");
        assert_eq!(entries[0].frequency_hz, 120_500_000);
        assert_eq!(entries[1].country, "New Zealand");
    }

    #[test]
    fn groups_hong_kong_macao_and_taiwan_under_china() {
        let cases = [
            ("HK", "Hong Kong", "Hong Kong SAR"),
            ("HKG", "Hong Kong SAR", "Hong Kong SAR"),
            ("MO", "Macau", "Macao SAR"),
            ("MAC", "Macao SAR", "Macao SAR"),
            ("TW", "Taiwan", "Taiwan Province"),
            ("TWN", "Taiwan Province", "Taiwan Province"),
        ];
        for (code, label, subdivision) in cases {
            assert_eq!(
                normalise_place(code, label),
                (
                    "China".to_owned(),
                    "CN".to_owned(),
                    Some(subdivision.to_owned())
                )
            );
        }

        assert_eq!(
            normalise_place("CHN", "China"),
            ("China".to_owned(), "CN".to_owned(), None)
        );
        assert_eq!(
            normalise_place("D", "Germany"),
            ("Germany".to_owned(), "D".to_owned(), None)
        );
    }

    #[test]
    fn groups_eibi_island_codes_under_their_parent_country() {
        for (code, country, country_code, subdivision) in [
            ("AZR", "Portugal", "PT", "Azores"),
            ("CNR", "Spain", "ES", "Canary Islands"),
            ("HWA", "United States", "US", "Hawaii"),
            ("ALS", "United States", "US", "Alaska"),
        ] {
            assert_eq!(
                normalise_place(code, code),
                (
                    country.to_owned(),
                    country_code.to_owned(),
                    Some(subdivision.to_owned())
                )
            );
        }
    }

    #[test]
    fn lists_grouped_facets_and_filters_entries() {
        let state = fixture_state();
        let all = state.list(&CatalogueQuery::default()).unwrap();
        assert_eq!(all.total, 4);
        assert_eq!(all.entries.len(), 4);
        assert_eq!(all.facets.services.len(), 2);
        assert!(
            all.facets
                .regions
                .iter()
                .any(|facet| facet.value == "global")
        );

        let global = state
            .list(&CatalogueQuery {
                service: Some("shortwave".to_owned()),
                region: Some("global".to_owned()),
                ..CatalogueQuery::default()
            })
            .unwrap();
        assert_eq!(global.total, 1);
        assert_eq!(global.entries[0].title, "China Radio Int.");

        let search = state
            .list(&CatalogueQuery {
                q: Some("Brisbane".to_owned()),
                ..CatalogueQuery::default()
            })
            .unwrap();
        assert_eq!(search.total, 1);
        assert_eq!(search.entries[0].title, "Brisbane Airport");
    }

    #[test]
    fn schedule_url_rolls_over_at_the_itu_seasons() {
        let january = NaiveDate::from_ymd_opt(2027, 1, 10)
            .unwrap()
            .and_hms_opt(0, 0, 0)
            .unwrap()
            .and_utc();
        let april = NaiveDate::from_ymd_opt(2027, 4, 10)
            .unwrap()
            .and_hms_opt(0, 0, 0)
            .unwrap()
            .and_utc();
        assert!(eibi_schedule_url(january).ends_with("sked-b26.csv"));
        assert!(eibi_schedule_url(april).ends_with("sked-a27.csv"));
    }
}
