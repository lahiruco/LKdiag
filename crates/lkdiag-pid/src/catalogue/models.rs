//! What the catalogue returns. Serialised in camelCase; TypeScript types are generated from here.
use crate::{
    decode::{DecodeSpec, Labels},
    engine::{Address, ModuleKey},
};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct CatalogueInfo {
    pub catalogue_version: String,
    pub schema_version: u32,
    pub snapshot_date: String,
    pub source_name: String,
    pub source_url: Option<String>,
    pub licence: String,
    pub attribution: String,
    pub makes: u32,
    pub models_with_data: u32,
    pub signals: u32,
    /// J1939 definitions. The pack has none.
    pub heavy_duty: u32,
}

#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct Make {
    pub slug: String,
    pub name: String,
    pub models: u32,
    pub models_with_data: u32,
    pub has_shared_list: bool,
}

/// The three states of the vehicle picker.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
#[serde(rename_all = "snake_case")]
pub enum VehicleState {
    OwnList,
    SharedOnly,
    NoData,
}

#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct Vehicle {
    pub slug: String,
    pub name: String,
    pub state: VehicleState,
    pub signals: u32,
    pub confirmed: u32,
    pub has_shared_list: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
#[serde(rename_all = "snake_case")]
pub enum ListRole {
    Standard,
    Model,
    MakeShared,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedList {
    #[serde(skip)]
    pub vehicle_id: i64,
    pub role: ListRole,
    pub slug: String,
    pub name: String,
    /// True when a year-specific list replaced the model's base list.
    pub year_variant: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Standard,
    Confirmed,
    Unconfirmed,
}

/// Which vehicle, and which of its signals. `slug: None` means standard OBD-II only.
#[derive(Debug, Clone, Default, Deserialize, TS)]
#[ts(export, optional_fields)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct SignalQuery {
    pub slug: Option<String>,
    pub year: Option<i32>,
    /// "Try shared list": off unless the user asks for it.
    #[ts(optional, as = "Option<bool>")]
    pub include_shared: bool,
    pub query: Option<String>,
    pub category: Option<String>,
    pub status: Option<Status>,
    /// Only these signals, for example those of a watchlist.
    pub uids: Option<Vec<String>>,
    /// A request or reply ID such as 7E0, or a module name.
    pub module: Option<String>,
    #[ts(optional, as = "Option<u32>")]
    pub offset: u32,
    pub limit: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
#[serde(rename_all = "snake_case")]
pub enum SignalKind {
    Number,
    Boolean,
    Enum,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Error,
    Warning,
    Info,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct Flag {
    pub rule: String,
    pub severity: Severity,
    pub detail: String,
}

/// Why a signal cannot be polled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
#[serde(rename_all = "snake_case")]
pub enum Blocked {
    /// The definition has an error and no correction.
    DefinitionError,
    /// K-line. Not supported yet.
    Transport,
}

#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct SignalSummary {
    pub uid: String,
    pub name: String,
    pub category: String,
    pub module: Option<String>,
    pub send_id: String,
    pub reply_id: Option<String>,
    pub ext_addr: Option<String>,
    pub transport: String,
    pub service: String,
    pub identifier: String,
    /// Diagnostic session the request needs, if any.
    pub session: Option<String>,
    pub kind: SignalKind,
    pub unit: Option<String>,
    pub unit_known: bool,
    pub list: ListRole,
    /// Worked out for the chosen model year, when there is one.
    pub status: Status,
    pub confirmed_years: Option<String>,
    pub suggested_metric: Option<String>,
    pub poll_interval_s: f64,
    /// True when `signal_override` corrects the source definition.
    pub corrected: bool,
    pub blocked: Option<Blocked>,
    pub flags: Vec<Flag>,
}

#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct SignalPage {
    pub total: u32,
    pub items: Vec<SignalSummary>,
}

#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct CategoryCount {
    pub category: String,
    pub signals: u32,
}

#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct EnumLabel {
    #[ts(type = "number")]
    pub raw: i64,
    pub label: String,
}

#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct Correction {
    pub formula: String,
    pub reason: String,
    pub evidence: String,
}

/// Everything the Definition tab shows. Independent of the chosen vehicle.
#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct SignalDetail {
    pub uid: String,
    pub name: String,
    pub description: Option<String>,
    /// The formula as the source gives it.
    pub source_formula: String,
    pub correction: Option<Correction>,
    /// Declared storage limits, after any correction. Not normal operating values.
    pub declared_min: Option<f64>,
    pub declared_max: Option<f64>,
    pub unit: Option<String>,
    pub unit_known: bool,
    pub labels: Vec<EnumLabel>,
    pub source_url: Option<String>,
    pub flags: Vec<Flag>,
}

/// What the decoder needs for one signal, with corrections applied.
#[derive(Debug, Clone, PartialEq)]
pub struct Definition {
    pub spec: DecodeSpec,
    pub labels: Labels,
}

/// How to ask for one signal, and what comes back.
#[derive(Debug, Clone, PartialEq)]
pub struct SignalRequest {
    pub to: Address,
    pub service: u8,
    pub identifier: Vec<u8>,
    /// Diagnostic session the module must be in. `None` for the default one.
    pub session: Option<u8>,
    pub definition: Definition,
}

/// A module that the lists of a vehicle mention.
#[derive(Debug, Clone, PartialEq)]
pub struct KnownModule {
    /// Without a reply ID. Those are in `replies`.
    pub to: Address,
    /// Every reply ID the lists give for it. Empty: the source gives none.
    pub replies: Vec<u32>,
    /// What the source calls it.
    pub name: Option<String>,
    /// The surest list it is in.
    pub list: ListRole,
}

impl KnownModule {
    pub fn key(&self) -> ModuleKey {
        self.to.module()
    }
}
