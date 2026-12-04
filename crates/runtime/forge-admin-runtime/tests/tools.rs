//! AdminResourceSpec → read-only MCP meta tools (Plan 3B Task 6).

use forge_admin_runtime::{build_admin_schema, mcp_admin_tools, AdminResourceSpec};

fn schema_with_orders_and_crm() -> forge_admin_runtime::AdminSchemaArtifact {
    let orders = AdminResourceSpec::new("orders", "orders.access")
        .named_action("create", "orders.create")
        .text_fields(["id", "title", "status"]);
    let crm = AdminResourceSpec::new("crm_accounts", "crm.access")
        .named_action("create", "crm.create")
        .text_fields(["id", "name"]);
    build_admin_schema(&[orders, crm])
}

#[test]
fn projects_exactly_four_frozen_meta_tools() {
    let tools = mcp_admin_tools(&schema_with_orders_and_crm());
    assert_eq!(tools.len(), 4);
    assert_eq!(tools[0].name, "admin.list_resources");
    assert!(tools.iter().any(|t| t.name == "admin.describe_resource"));
    assert!(tools.iter().any(|t| t.name == "admin.query_records"));
    assert!(tools.iter().any(|t| t.name == "admin.get_record"));
    assert!(tools.iter().all(|t| t.read_only));
    assert!(!tools.iter().any(|t| t.name.contains("admin.resource.")));
}

#[test]
fn query_and_get_require_resource_enum_from_schema() {
    let schema = schema_with_orders_and_crm();
    let tools = mcp_admin_tools(&schema);
    let query = tools
        .iter()
        .find(|t| t.name == "admin.query_records")
        .expect("query tool");
    let resource = &query.input_schema["properties"]["resource"];
    let enums = resource["enum"]
        .as_array()
        .expect("resource enum")
        .iter()
        .filter_map(|v| v.as_str())
        .collect::<Vec<_>>();
    assert!(enums.contains(&"orders"));
    assert!(enums.contains(&"crm_accounts"));
    assert!(query.input_schema["required"]
        .as_array()
        .unwrap()
        .iter()
        .any(|v| v.as_str() == Some("resource")));
}
