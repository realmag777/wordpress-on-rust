//! Typed hook payloads (constitution 7.4).
//!
//! Every action and filter has a declared payload type. The core checks the
//! payload going into a hook and, for filters, the value coming back, so a
//! filter on a money value cannot return a bare number.

use crate::money::Money;
use serde::{Deserialize, Serialize};
use serde_json::Value as Json;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PayloadType {
    /// Plain text.
    String,
    /// HTML fragment.
    Html,
    Int,
    Bool,
    Money,
    /// A post object as produced by the core (must have "id" and "type").
    Post,
    /// The price pipeline context (see [`PriceContext`]).
    Price,
    /// Any JSON object.
    Object,
    /// Anything.
    Json,
}

impl PayloadType {
    pub fn check(&self, v: &Json) -> Result<(), String> {
        let ok = match self {
            PayloadType::String | PayloadType::Html => v.is_string(),
            PayloadType::Int => v.is_i64() || v.is_u64(),
            PayloadType::Bool => v.is_boolean(),
            PayloadType::Money => serde_json::from_value::<Money>(v.clone()).is_ok(),
            PayloadType::Post => v.get("id").is_some() && v.get("type").is_some(),
            PayloadType::Price => serde_json::from_value::<PriceContext>(v.clone()).is_ok(),
            PayloadType::Object => v.is_object(),
            PayloadType::Json => true,
        };
        if ok {
            Ok(())
        } else {
            Err(format!("payload does not match type {:?}", self))
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HookKind {
    Action,
    Filter,
}

/// Declaration of a hook (core hooks are built in; plugins declare theirs in
/// plugin.json under `hooks.defines`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HookDecl {
    pub name: String,
    pub kind: HookKind,
    pub payload: PayloadType,
    #[serde(default)]
    pub description: String,
}

/// State carried through the `price` pipeline.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PriceContext {
    /// Product (post) id, 0 for ad-hoc prices.
    #[serde(default)]
    pub product_id: i64,
    #[serde(default = "one")]
    pub quantity: i64,
    /// Current value; in the base currency until `currency_conversion`.
    pub price: Money,
    /// Regular price before rules, in the base currency.
    #[serde(default)]
    pub regular: Option<Money>,
    /// Requested display currency.
    pub target_currency: String,
    /// Formatted value, set by the `display` stage.
    #[serde(default)]
    pub display: Option<String>,
    /// Free-form data a stage wants to pass to later stages (applied rules...).
    #[serde(default)]
    pub notes: serde_json::Map<String, Json>,
    /// Logged-in user, if any.
    #[serde(default)]
    pub user_id: Option<i64>,
}
fn one() -> i64 {
    1
}
