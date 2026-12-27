use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize)]
pub struct CatalogueEntry {
    pub id: i64,
    pub source: String,
    pub service: String,
    pub service_label: String,
    pub region: String,
    pub region_label: String,
    pub country: String,
    pub country_code: String,
    pub subdivision: Option<String>,
    pub title: String,
    pub subtitle: Option<String>,
    pub frequency_hz: Option<i64>,
    pub modulation: Option<String>,
    pub time_utc: Option<String>,
    pub days: Option<String>,
    pub language: Option<String>,
    pub location: Option<String>,
    pub details: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CatalogueFacet {
    pub value: String,
    pub label: String,
    pub count: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct CatalogueFacets {
    pub services: Vec<CatalogueFacet>,
    pub regions: Vec<CatalogueFacet>,
    pub countries: Vec<CatalogueFacet>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CatalogueSourceSummary {
    pub id: String,
    pub label: String,
    pub url: String,
    pub entry_count: i64,
    pub last_refresh: Option<String>,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CatalogueResponse {
    pub last_refresh: Option<String>,
    pub sources: Vec<CatalogueSourceSummary>,
    pub total: i64,
    pub limit: i64,
    pub entries: Vec<CatalogueEntry>,
    pub facets: CatalogueFacets,
}

#[derive(Debug, Clone, Serialize)]
pub struct CatalogueRefreshReport {
    pub refreshed_at: String,
    pub total_entries: i64,
    pub sources: Vec<CatalogueSourceSummary>,
}

#[derive(Debug, Default, Deserialize)]
pub struct CatalogueQuery {
    pub service: Option<String>,
    pub region: Option<String>,
    pub country: Option<String>,
    pub q: Option<String>,
    pub limit: Option<i64>,
}

#[derive(Clone)]
pub(super) struct EntryRecord {
    pub(super) source: &'static str,
    pub(super) service: &'static str,
    pub(super) service_label: &'static str,
    pub(super) region: &'static str,
    pub(super) region_label: &'static str,
    pub(super) country: String,
    pub(super) country_code: String,
    pub(super) subdivision: Option<String>,
    pub(super) title: String,
    pub(super) subtitle: Option<String>,
    pub(super) frequency_hz: i64,
    pub(super) modulation: &'static str,
    pub(super) time_utc: Option<String>,
    pub(super) days: Option<String>,
    pub(super) language: Option<String>,
    pub(super) location: Option<String>,
    pub(super) details: Option<String>,
}

pub(super) type SourceOutcome = Result<Vec<EntryRecord>, String>;
