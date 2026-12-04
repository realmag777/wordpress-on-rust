//! my-orders: quick orders over REST (third-party test plugin).
#![forbid(unsafe_code)]

use wprust_sdk::prelude::*;

#[derive(Default)]
pub struct Plugin;

fn order_view(it: &Json) -> Json {
    let m = &it["meta"];
    json!({
        "id": it["id"], "title": it["title_raw"], "product_id": m["product_id"], "qty": m["qty"],
        "total": m["total"]["amount"], "currency": m["total"]["currency"], "owner_id": m["owner_id"],
    })
}

/// GET /api/my-orders/{id}
fn get_order(host: &Host, req: Request) -> PResult<Json> {
    let id: i64 = req.params.get("id").and_then(|v| v.parse().ok()).ok_or("bad id")?;
    let spec: QuerySpec = serde_json::from_value(json!({"type": "customer_order", "status": "any", "ids": [id], "limit": 1})).map_err(|e| e.to_string())?;
    let r = host.query(&spec)?;
    let it = r.items.first().ok_or("404: order not found")?;
    // Only the customer who placed the order may read it (the same answer as for a missing order).
    if req.user_id.is_none() || it["meta"]["owner_id"].as_i64() != req.user_id {
        return Err("404: order not found".into());
    }
    Ok(order_view(it))
}

/// POST /api/my-orders
fn create_order(host: &Host, req: Request) -> PResult<Json> {
    let product_id = req.input["product_id"].as_i64().ok_or("product_id")?;
    let qty = req.input["qty"].as_i64().ok_or("qty")?;
    // The price comes from the published product, never from the buyer (the "price" field is ignored).
    let spec: QuerySpec = serde_json::from_value(json!({"type": "product", "status": "publish", "ids": [product_id], "limit": 1})).map_err(|e| e.to_string())?;
    let product = host.query(&spec)?.items.into_iter().next().ok_or("404: product not found")?;
    let money = |v: &Json| serde_json::from_value::<Money>(v.clone()).ok().filter(|m| !m.is_zero() && !m.is_negative());
    let unit = match (money(&product["meta"]["price"]), money(&product["meta"]["sale_price"])) {
        (Some(p), Some(s)) if s.checked_cmp(&p).map(|o| o.is_lt()).unwrap_or(false) => s,
        (Some(p), _) => p,
        _ => return Err("422: the product has no price".into()),
    };
    let total = unit.times(qty).map_err(|e| e.to_string())?;
    let id = host.post_save(&json!({
        "type": "customer_order", "status": "publish", "title": format!("Quick order of product {product_id}"),
        "meta": {"owner_id": req.user_id, "product_id": product_id, "qty": qty, "total": total}
    }))?;
    Ok(json!({"id": id, "total": total.amount().normalize().to_string()}))
}

/// GET /api/my-orders (new in 0.2.0)
fn list_orders(host: &Host, req: Request) -> PResult<Json> {
    let uid = req.user_id.ok_or("login required")?;
    let spec: QuerySpec = serde_json::from_value(json!({"type": "customer_order", "status": "any", "limit": 20, "meta": [{"key": "owner_id", "value": uid}]})).map_err(|e| e.to_string())?;
    let r = host.query(&spec)?;
    Ok(json!({"orders": r.items.iter().map(|it| json!({"id": it["id"], "title": it["title_raw"], "total": it["meta"]["total"]["amount"], "currency": it["meta"]["total"]["currency"]})).collect::<Vec<_>>()}))
}

impl wprust_sdk::Plugin for Plugin {
    fn register(&mut self, r: &mut Registrar, _host: &Host) -> PResult<()> {
        r.rest("get", get_order);
        r.rest("create", create_order);
        r.rest("list", list_orders);
        Ok(())
    }
}

wprust_sdk::export_plugin!(Plugin);
