//! Query specification for the core query engine (constitution 7.7).
//!
//! The same spec is used by theme templates (`query(...)`), the admin list
//! screens, MCP tools and plugins, so no one writes SQL for typical selections.

use serde::{Deserialize, Serialize};
use serde_json::Value as Json;

/// Accepts either a single value or a list in JSON.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(untagged)]
pub enum OneOrMany<T> {
    One(T),
    Many(Vec<T>),
}

impl<T: Clone> OneOrMany<T> {
    pub fn to_vec(&self) -> Vec<T> {
        match self {
            OneOrMany::One(v) => vec![v.clone()],
            OneOrMany::Many(v) => v.clone(),
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum MetaOp {
    #[default]
    Eq,
    Ne,
    Lt,
    Lte,
    Gt,
    Gte,
    In,
    NotIn,
    Between,
    Like,
    Exists,
    NotExists,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MetaFilter {
    pub key: String,
    #[serde(default)]
    pub op: MetaOp,
    #[serde(default)]
    pub value: Json,
    /// Optional language for translatable fields.
    #[serde(default)]
    pub lang: Option<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum TaxOp {
    #[default]
    In,
    And,
    NotIn,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaxFilter {
    pub taxonomy: String,
    /// Term slugs or numeric ids.
    pub terms: Vec<Json>,
    #[serde(default)]
    pub op: TaxOp,
    #[serde(default = "yes")]
    pub include_children: bool,
    /// Facet counts keep this filter (the term of a term archive); other filters of the same
    /// taxonomy are left out of its facet as usual (disjunctive facets).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub keep_in_facets: bool,
}
fn yes() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FacetKind {
    Tax,
    Meta,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FacetSpec {
    pub kind: FacetKind,
    /// Taxonomy id for `tax`, meta key for `meta`.
    pub key: String,
    /// Numeric ranges for meta facets: [[0,10],[10,50],[50,null]].
    #[serde(default)]
    pub ranges: Option<Vec<(Option<Json>, Option<Json>)>>,
    #[serde(default)]
    pub limit: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct QuerySpec {
    /// Content type(s); default "post".
    #[serde(default, rename = "type")]
    pub types: Option<OneOrMany<String>>,
    /// Status(es); default "publish". "any" means every status except trash/auto-draft.
    #[serde(default)]
    pub status: Option<OneOrMany<String>>,
    #[serde(default)]
    pub search: Option<String>,
    #[serde(default)]
    pub ids: Option<Vec<i64>>,
    #[serde(default)]
    pub exclude: Option<Vec<i64>>,
    #[serde(default)]
    pub slug: Option<String>,
    #[serde(default)]
    pub parent: Option<i64>,
    #[serde(default)]
    pub author: Option<i64>,
    /// Any of these authors (WordPress author__in).
    #[serde(default)]
    pub authors: Option<Vec<i64>>,
    /// MIME filter, comma separated: a family ("image") or a full type ("application/pdf").
    #[serde(default)]
    pub mime: Option<String>,
    #[serde(default)]
    pub meta: Vec<MetaFilter>,
    #[serde(default)]
    pub tax: Vec<TaxFilter>,
    /// "YYYY-MM" or "YYYY-MM-DD" style date window (inclusive).
    #[serde(default)]
    pub date_from: Option<String>,
    #[serde(default)]
    pub date_to: Option<String>,
    /// Ordering: "date_desc" (default), "date_asc", "title_asc", "modified_desc",
    /// "menu_order_asc", "id_desc", "rand", or "meta.<key>_asc|desc".
    #[serde(default)]
    pub order: Option<String>,
    #[serde(default)]
    pub limit: Option<u32>,
    #[serde(default)]
    pub page: Option<u32>,
    #[serde(default)]
    pub offset: Option<u32>,
    /// Content language; default is the site default language.
    #[serde(default)]
    pub lang: Option<String>,
    #[serde(default)]
    pub facets: Vec<FacetSpec>,
    /// Only count, do not load items.
    #[serde(default)]
    pub count_only: bool,
    /// Load these meta keys into each item (default: all declared fields).
    #[serde(default)]
    pub with_meta: Option<Vec<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FacetBucket {
    pub value: Json,
    pub label: String,
    pub count: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueryResult {
    pub items: Vec<Json>,
    pub total: u64,
    pub page: u32,
    pub pages: u32,
    pub per_page: u32,
    #[serde(default)]
    pub facets: serde_json::Map<String, Json>,
}
