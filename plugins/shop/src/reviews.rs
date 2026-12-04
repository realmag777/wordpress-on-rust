//! Product reviews: comments of type "review" with a 1–5 rating (core comments), the
//! WooCommerce review rules (rating required, verified owners only) and the product
//! counters average_rating / review_count used by sorting and the stars.

use wprust_sdk::prelude::*;

fn setting_bool(host: &Host, key: &str, def: bool) -> bool {
    host.setting("shop_products", key).ok().and_then(|v| v.as_bool()).unwrap_or(def)
}

fn rating_of(meta: &Json) -> Option<i64> {
    meta["rating"].as_i64().or_else(|| meta["rating"].as_str().and_then(|s| s.parse().ok())).filter(|r| (1..=5).contains(r))
}

/// Front form of a product: the comment becomes a review with its rating.
pub fn pre_save(host: &Host, mut value: Json, args: &Json) -> PResult<Json> {
    if args["post_type"].as_str() != Some("product") {
        return Ok(value);
    }
    if !setting_bool(host, "enable_reviews", true) {
        value["error"] = json!("Reviews are closed for this product.");
        return Ok(value);
    }
    if setting_bool(host, "review_verified_required", false) {
        // Orders come in stage 5: until then nobody is a verified owner.
        value["error"] = json!("Only logged in customers who have purchased this product may leave a review.");
        return Ok(value);
    }
    let rating = args["form"]["rating"].as_str().and_then(|r| r.parse::<i64>().ok()).filter(|r| (1..=5).contains(r));
    if rating.is_none() && setting_bool(host, "review_rating_required", true) {
        value["error"] = json!("Please select a rating.");
        return Ok(value);
    }
    value["type"] = json!("review");
    if let Some(r) = rating {
        value["meta"]["rating"] = json!(r);
    }
    Ok(value)
}

/// (average with 2 decimals, count, counts per star) of the approved reviews of a product.
pub fn stats(host: &Host, product_id: i64) -> PResult<(String, i64, Json)> {
    let r = host.call("comments.list", &json!({"post_id": product_id, "type": "review", "status": "approved", "limit": 5000}))?;
    let mut counts = [0i64; 6];
    let (mut sum, mut n) = (0i64, 0i64);
    for c in r["items"].as_array().cloned().unwrap_or_default() {
        if let Some(v) = rating_of(&c["meta"]) {
            counts[v as usize] += 1;
            sum += v;
            n += 1;
        }
    }
    let avg = if n > 0 { format!("{:.2}", sum as f64 / n as f64) } else { "0".into() };
    let per = json!({"1": counts[1], "2": counts[2], "3": counts[3], "4": counts[4], "5": counts[5]});
    Ok((avg, n, per))
}

/// After any change of a review: recount the product (approved reviews with a rating).
pub fn recount(host: &Host, product_id: i64) -> PResult<(String, i64)> {
    let (avg, n, per) = stats(host, product_id)?;
    host.meta_set("post", product_id, "average_rating", &json!(avg))?;
    host.meta_set("post", product_id, "review_count", &json!(n))?;
    host.meta_set("post", product_id, "rating_counts", &per)?;
    Ok((avg, n))
}

pub fn on_changed(host: &Host, doc: &Json) -> PResult<()> {
    if doc["post_type"].as_str() == Some("product") && doc["type"].as_str() == Some("review") {
        recount(host, doc["post_id"].as_i64().unwrap_or(0))?;
    }
    Ok(())
}

/// Stars like WooCommerce's .star-rating; the width comes from a class (no inline styles).
pub fn stars_html(avg: f64, count: i64) -> String {
    if count <= 0 || avg <= 0.0 {
        return String::new();
    }
    let step = ((avg * 2.0).round() as i64).clamp(0, 10);
    format!(
        "<div class=\"star-rating stars-{step}\" role=\"img\" aria-label=\"Rated {avg:.2} out of 5\"><span>Rated <strong class=\"rating\">{avg:.2}</strong> out of 5 based on <span class=\"rating\">{count}</span> customer rating{}</span></div>",
        if count == 1 { "" } else { "s" }
    )
}

pub fn rating_html(item: &Json) -> String {
    let m = &item["meta"];
    let avg = m["average_rating"].as_f64().or_else(|| m["average_rating"].as_str().and_then(|s| s.parse().ok())).unwrap_or(0.0);
    let count = m["review_count"].as_i64().or_else(|| m["review_count"].as_str().and_then(|s| s.parse().ok())).unwrap_or(0);
    stars_html(avg, count)
}

/// reviews.save (import and admin): a review with its rating, then the product recount.
pub fn save(host: &Host, input: &Json) -> PResult<Json> {
    let product_id = input["product_id"].as_i64().unwrap_or(0);
    let rating = input["rating"].as_i64().filter(|r| (1..=5).contains(r)).ok_or("rating must be 1-5")?;
    let mut meta = json!({"rating": rating});
    if input["verified"].as_bool() == Some(true) {
        meta["verified"] = json!(true);
    }
    let r = host.call(
        "comments.insert",
        &json!({
            "post_id": product_id, "type": "review",
            "author": input["author"], "author_email": input["email"].as_str().unwrap_or(""),
            "content": input["content"], "status": input["status"].as_str().unwrap_or("approved"),
            "created": input["created"].as_str().unwrap_or(""), "meta": meta,
        }),
    )?;
    let (avg, n) = recount(host, product_id)?;
    Ok(json!({"id": r["id"], "average_rating": avg, "review_count": n}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stars() {
        assert_eq!(stars_html(0.0, 0), "");
        assert!(stars_html(4.5, 2).contains("stars-9"));
        assert!(stars_html(4.26, 3).contains("Rated 4.26 out of 5"));
        assert!(stars_html(5.0, 1).contains("1</span> customer rating</span>"));
    }
}
