//! One content scenario against every data provider: SQLite always, MariaDB when
//! TEST_MARIADB_DSN points to an empty test database (e.g. on the Linux test server).
//! The site root is the repository itself; the database comes from DB_DSN.

use wprust_core::app::{App, StartOptions};
use wprust_core::{content, meta, query, transients, users};
use wprust_types::query::QuerySpec;
use serde_json::json;
use std::path::PathBuf;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf()
}

async fn scenario(dsn: &str) {
    std::env::set_var("DB_DSN", dsn);
    let app = App::start(repo_root(), StartOptions { skip_build_check: true, no_plugins: true, migrate: true, ..Default::default() }).await.unwrap();
    let admin = users::User { id: 1, role: "administrator".into(), ..Default::default() };
    let tag = wprust_core::util::random_hex(4);

    // A product with typed meta (money, int) and a category.
    let id = content::save(
        &app,
        content::PostInput {
            ptype: Some("product".into()),
            status: Some("publish".into()),
            title: Some(format!("Test lamp {tag}")),
            content: Some("<p>Warm light</p><script>alert(1)</script>".into()),
            meta: serde_json::from_value(json!({"price": {"amount": "49.90", "currency": "EUR"}, "stock": 7, "sku": format!("L-{tag}")})).unwrap(),
            terms: serde_json::from_value(json!({"product_cat": [format!("Lamps {tag}")]})).unwrap(),
            ..Default::default()
        },
        Some(&admin),
    )
    .await
    .unwrap();
    let p = content::get(&app, id).await.unwrap().unwrap();
    assert_eq!(p.status, "publish");
    let price = meta::get(&app, &content::db_for(&app, "product"), &meta::Obj::post("product", id), "price", None).await.unwrap();
    assert_eq!(price, json!({"amount": "49.9", "currency": "EUR"}), "money keeps its decimal value");
    let stock = meta::get(&app, &content::db_for(&app, "product"), &meta::Obj::post("product", id), "stock", None).await.unwrap();
    assert_eq!(stock, json!(7));

    // A float for money is refused (law: no floats for money).
    let bad = content::save(
        &app,
        content::PostInput { id: Some(id), meta: serde_json::from_value(json!({"price": 12.5})).unwrap(), ..Default::default() },
        Some(&admin),
    )
    .await;
    assert!(bad.is_err(), "a float price must be refused");

    // Query by typed meta and by term.
    let spec: QuerySpec = serde_json::from_value(json!({"type": "product", "meta": [{"key": "sku", "value": format!("L-{tag}")}]})).unwrap();
    let r = query::run(&app, &spec).await.unwrap();
    assert_eq!(r.total, 1);
    // An author (no unfiltered_html) cannot store scripts; the admin can, like in WordPress,
    // and the front strips them when printing (the theme filter `safe` sanitizes).
    let author = users::User { id: 1, role: "author".into(), ..Default::default() };
    let aid = content::save(
        &app,
        content::PostInput { ptype: Some("post".into()), status: Some("draft".into()), title: Some(format!("Author post {tag}")), content: Some("<p>Hi</p><script>alert(1)</script><img src=x onerror=alert(2)>".into()), ..Default::default() },
        Some(&author),
    )
    .await
    .unwrap();
    let stored = content::get(&app, aid).await.unwrap().unwrap().content;
    assert!(stored.contains("Hi") && !stored.contains("<script") && !stored.contains("onerror"), "author content is sanitized on input: {stored}");
    assert!(!wprust_core::security::sanitize_html(&p.content).contains("<script"), "the output sanitizer strips admin scripts");
    let spec: QuerySpec = serde_json::from_value(json!({"type": "product", "meta": [{"key": "stock", "op": "gte", "value": 5}]})).unwrap();
    assert!(query::run(&app, &spec).await.unwrap().items.iter().any(|it| it["id"] == json!(id)));
    let spec: QuerySpec = serde_json::from_value(json!({"type": "product", "tax": [{"taxonomy": "product_cat", "terms": [format!("lamps-{tag}")]}]})).unwrap();
    assert_eq!(query::run(&app, &spec).await.unwrap().total, 1);

    // Facets are disjunctive: a filter on product_cat leaves product_cat out of its own counts,
    // except a filter kept in facets (the term of a term archive).
    let other = content::save(
        &app,
        content::PostInput { ptype: Some("product".into()), status: Some("publish".into()), title: Some(format!("Test bulb {tag}")), terms: serde_json::from_value(json!({"product_cat": [format!("Bulbs {tag}")]})).unwrap(), ..Default::default() },
        Some(&admin),
    )
    .await
    .unwrap();
    let cat_facet = |keep: bool| json!({"type": "product", "tax": [{"taxonomy": "product_cat", "terms": [format!("lamps-{tag}")], "keep_in_facets": keep}], "facets": [{"kind": "tax", "key": "product_cat", "limit": 500}]});
    let slugs = |r: &wprust_types::query::QueryResult| -> Vec<String> { r.facets["product_cat"].as_array().unwrap().iter().filter_map(|f| f["value"].as_str().map(String::from)).filter(|s| s.ends_with(&tag)).collect() };
    let open = query::run(&app, &serde_json::from_value(cat_facet(false)).unwrap()).await.unwrap();
    assert!(slugs(&open).contains(&format!("bulbs-{tag}")), "a visitor's category choice does not narrow the category counts");
    let kept = query::run(&app, &serde_json::from_value(cat_facet(true)).unwrap()).await.unwrap();
    assert_eq!(slugs(&kept), vec![format!("lamps-{tag}")], "the archive term narrows the category counts");
    content::delete(&app, other).await.unwrap();

    // Update creates a revision; deleting published content leaves a 410.
    content::save(&app, content::PostInput { id: Some(id), title: Some(format!("Test lamp {tag} v2")), ..Default::default() }, Some(&admin)).await.unwrap();
    let url = content::permalink(&app, &content::get(&app, id).await.unwrap().unwrap(), None).await.unwrap();
    content::delete(&app, id).await.unwrap();
    assert!(content::get(&app, id).await.unwrap().is_none());
    let path = url.strip_prefix(&app.site_url()).unwrap().to_string();
    let gone = wprust_core::seo::find_redirect(&app, &path).await.unwrap();
    assert_eq!(gone.map(|g| g.1), Some(410), "deleted content answers 410 Gone");

    // Users: argon2 for new passwords; WordPress phpass hashes are accepted.
    let login = format!("u{tag}");
    let uid = users::create(
        &app,
        serde_json::from_value(json!({"login": login, "email": format!("{login}@example.com"), "password": "correct horse 42", "role": "subscriber"})).unwrap(),
    )
    .await
    .unwrap();
    assert!(uid > 0);
    assert!(users::authenticate(&app, &login, "correct horse 42").await.is_ok());
    assert!(users::authenticate(&app, &login, "wrong").await.is_err());

    // Transients have a lifetime; more than 30 days is refused.
    let db = app.db();
    transients::set(db, "test", &format!("test:{tag}"), &json!({"a": 1}), 60).await.unwrap();
    assert_eq!(transients::get(db, &format!("test:{tag}")).await.unwrap(), Some(json!({"a": 1})));
    assert!(transients::set(db, "test", &format!("test:{tag}2"), &json!(1), 31 * 86400).await.is_err());

    // Settings are typed.
    app.settings.set(db, &app.reg, "general", "blogname", &json!("Provider test")).await.unwrap();
    assert!(app.settings.set(db, &app.reg, "reading", "posts_per_page", &json!("ten")).await.is_err());
}

// One test runs the providers one after another: the scenario sets DB_DSN for the whole process.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn content_scenario_on_every_provider() {
    let f = std::env::temp_dir().join(format!("bs-int-{}.db", wprust_core::util::random_hex(4)));
    scenario(&format!("sqlite://{}?mode=rwc", f.display())).await;
    let _ = std::fs::remove_file(&f);
    match std::env::var("TEST_MARIADB_DSN") {
        Ok(dsn) => scenario(&dsn).await,
        Err(_) => eprintln!("TEST_MARIADB_DSN is not set: MariaDB scenario skipped"),
    }
}
