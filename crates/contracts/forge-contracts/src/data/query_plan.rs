//! Typed query plan (secure plan supplied by Admin/Auth layers).

use crate::data::filter::FilterExpr;
use crate::data::query::SortDirection;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Projection {
    All,
    Fields(Vec<String>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pagination {
    Offset { start: u64, limit: u64 },
    Cursor { after: Option<String>, limit: u64 },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SortSpec {
    pub field: String,
    pub direction: SortDirection,
}

/// Logical query against a resource. Physical SQL compilation lives in `forge-data`.
#[derive(Debug, Clone, PartialEq)]
pub struct QueryPlan {
    pub resource_id: String,
    pub filters: Vec<FilterExpr>,
    pub sort: Vec<SortSpec>,
    pub projection: Projection,
    pub pagination: Option<Pagination>,
}

impl QueryPlan {
    pub fn new(resource_id: impl Into<String>) -> Self {
        Self {
            resource_id: resource_id.into(),
            filters: Vec::new(),
            sort: Vec::new(),
            projection: Projection::All,
            pagination: None,
        }
    }

    pub fn filter(mut self, expr: FilterExpr) -> Self {
        self.filters.push(expr);
        self
    }

    pub fn order_by(mut self, field: impl Into<String>, direction: SortDirection) -> Self {
        self.sort.push(SortSpec {
            field: field.into(),
            direction,
        });
        self
    }

    pub fn project(mut self, projection: Projection) -> Self {
        self.projection = projection;
        self
    }

    pub fn paginate(mut self, pagination: Pagination) -> Self {
        self.pagination = Some(pagination);
        self
    }
}
