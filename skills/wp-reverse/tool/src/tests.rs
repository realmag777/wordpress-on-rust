//! End-to-end tests on small PHP snippets.

use crate::input::{Source, SourceFile};
use serde_json::{json, Value};

fn run(files: &[(&str, &str)]) -> Value {
    let src = Source {
        files: files
            .iter()
            .map(|(p, c)| SourceFile { path: p.to_string(), size: c.len() as u64, data: Some(c.as_bytes().to_vec()) })
            .collect(),
        skipped: Vec::new(),
    };
    crate::analyze(src, "test")
}

fn find<'v>(list: &'v Value, key: &str, val: &str) -> &'v Value {
    list.as_array()
        .and_then(|a| a.iter().find(|x| x[key] == json!(val)))
        .unwrap_or_else(|| panic!("no item with {}={} in {}", key, val, serde_json::to_string_pretty(list).unwrap()))
}

const MAIN: &str = r#"<?php
/*
 * Plugin Name: Demo Shop Tools
 * Version: 2.0.1
 * Requires at least: 6.2
 * Text Domain: demo
 * Requires Plugins: woocommerce
 */
if ( ! class_exists( 'WooCommerce' ) ) { return; }

class Demo {
    private $table = 'demo_log';

    public function __construct() {
        global $wpdb;
        $this->table = $wpdb->prefix . $this->table;
        add_action( 'init', array( $this, 'register' ) );
        add_action( 'wp_ajax_demo_save', array( $this, 'save' ) );
        add_action( 'wp_ajax_nopriv_demo_price', array( $this, 'price' ) );
        add_action( 'wp_ajax_demo_safe', array( $this, 'safe' ) );
        add_filter( 'woocommerce_product_get_price', array( $this, 'filter_price' ), 99, 2 );
        add_shortcode( 'demo_box', array( $this, 'box' ) );
        add_shortcode( 'demo_direct', array( $this, 'direct' ) );
        add_action( 'rest_api_init', function () {
            register_rest_route( 'demo/v1', '/rates', array(
                'methods' => 'GET',
                'callback' => array( $this, 'rates' ),
                'permission_callback' => '__return_true',
            ) );
            register_rest_route( 'demo/v1', '/open', array( 'methods' => 'GET', 'callback' => '__return_empty_array', 'permission_callback' => function () { return true; } ) );
            register_rest_route( 'demo/v1', '/admin', array(
                array( 'methods' => 'POST', 'callback' => array( $this, 'rates' ) ),
            ) );
        } );
        add_filter( 'cron_schedules', function ( $s ) {
            $s['demo_hourly'] = array( 'interval' => 3600, 'display' => 'Hourly' );
            return $s;
        } );
        if ( ! wp_next_scheduled( 'demo_sync' ) ) {
            wp_schedule_event( time(), 'demo_hourly', 'demo_sync' );
        }
        add_action( 'demo_sync', array( $this, 'sync' ) );
    }

    public function register() {
        $args = array( 'public' => true, 'label' => __( 'Books', 'demo' ), 'supports' => array( 'title', 'editor' ) );
        register_post_type( 'book', $args );
        register_taxonomy( 'genre', 'book', array( 'hierarchical' => true ) );
        add_menu_page( 'Demo', 'Demo', 'manage_options', 'demo', array( $this, 'page' ) );
        add_meta_box( 'demo_box', 'Demo', array( $this, 'metabox' ), 'product' );
        register_setting( 'demo_group', 'demo_currency' );
        wp_enqueue_script( 'demo-js', plugins_url( 'js/demo.js', __FILE__ ), array( 'jquery' ), '1.0', true );
        wp_localize_script( 'demo-js', 'demoData', array( 'ajax' => admin_url( 'admin-ajax.php' ), 'nonce' => wp_create_nonce( 'demo' ) ) );
    }

    public function save() {
        $v = sanitize_text_field( $_POST['v'] );
        update_option( 'demo_mode', $v );
        $this->helper();
    }

    private function helper() {
        update_post_meta( 1, '_demo_price', floatval( $_POST['p'] ) );
    }

    public function safe() {
        check_ajax_referer( 'demo', 'nonce' );
        if ( ! current_user_can( 'manage_woocommerce' ) ) { wp_die(); }
        update_option( 'demo_rate', 1.5 );
    }

    public function price() {
        global $wpdb;
        $id = $_GET['id'];
        $row = $wpdb->get_row( "SELECT * FROM {$wpdb->prefix}demo_log WHERE id = $id" );
        $ok = $wpdb->get_var( $wpdb->prepare( "SELECT COUNT(*) FROM {$this->table} WHERE id = %d", $id ) );
        $views = (int) get_post_meta( $id, '_demo_views', true );
        if ( get_option( 'demo_enabled', 'no' ) === 'yes' ) { echo esc_html( $row->name ); }
        wp_send_json( wc_price( $row->amount ) );
    }

    public function box( $atts ) {
        $atts = shortcode_atts( array( 'currency' => 'EUR', 'show_flag' => 1 ), $atts, 'demo_box' );
        $r = wp_remote_get( 'https://api.example-rates.com/v1/latest' );
        set_transient( 'demo_rates', $r, HOUR_IN_SECONDS );
        return '';
    }

    public function install() {
        global $wpdb;
        $sql = "CREATE TABLE {$wpdb->prefix}demo_log (
            id bigint(20) NOT NULL AUTO_INCREMENT,
            amount decimal(10,2) NOT NULL,
            created datetime NOT NULL,
            PRIMARY KEY  (id)
        );";
        dbDelta( $sql );
    }

    public function rates() { return array(); }
    public function direct( $atts ) { return intval( $atts['id'] ) . $atts['sku']; }
    public function sync() { $x = base64_decode( 'eA==' ); eval( $x ); }
    public function filter_price( $p, $product ) { return $product->get_meta( '_demo_fixed_price' ); }
    public function page() {}
    public function metabox() {}
}
new Demo();

class Demo_Widget extends WP_Widget {
    public function __construct() { parent::__construct( 'demo_widget', 'Demo Widget', array( 'description' => 'x' ) ); }
    public function widget( $args, $instance ) {}
}
add_action( 'widgets_init', function () { register_widget( 'Demo_Widget' ); } );
"#;

#[test]
fn full_pipeline_on_snippet() {
    let m = run(&[("demo/demo.php", MAIN), ("demo/broken.php", "<?php function ok() { return 1; }\nfunction bad( { \n")]);
    // header
    assert_eq!(m["meta"]["kind"], "plugin");
    assert_eq!(m["meta"]["header"]["name"], "Demo Shop Tools");
    assert_eq!(m["meta"]["header"]["version"], "2.0.1");
    // hooks
    let h = find(&m["hooks"]["registered"], "hook", "woocommerce_product_get_price");
    assert_eq!(h["priority"], 99);
    assert_eq!(h["callback"], "Demo::filter_price");
    assert_eq!(h["callback_resolved"], "Demo::filter_price");
    assert_eq!(h["origin"], "woocommerce");
    // content model
    let pt = find(&m["post_types"], "name", "book");
    assert_eq!(pt["args"]["public"], true);
    assert_eq!(pt["args"]["label"], "Books");
    assert_eq!(find(&m["taxonomies"], "name", "genre")["args"]["hierarchical"], true);
    // meta keys with types
    assert_eq!(find(&m["meta_keys"], "key", "_demo_price")["wprust_type"], "money");
    assert_eq!(find(&m["meta_keys"], "key", "_demo_views")["wprust_type"], "int");
    assert_eq!(find(&m["meta_keys"], "key", "_demo_fixed_price")["object"], "wc_object");
    // options
    assert_eq!(find(&m["options"]["keys"], "key", "demo_enabled")["wprust_type"], "bool");
    assert_eq!(find(&m["options"]["keys"], "key", "demo_rate")["wprust_type"], "decimal");
    assert_eq!(m["options"]["settings_api"][0]["option"], "demo_currency");
    // admin
    assert_eq!(m["admin"]["pages"][0]["slug"], "demo");
    assert_eq!(m["admin"]["metaboxes"][0]["id"], "demo_box");
    // shortcodes with attributes
    let sc = find(&m["shortcodes"], "tag", "demo_box");
    assert_eq!(sc["attributes"], json!({ "currency": "EUR", "show_flag": 1 }));
    assert_eq!(find(&m["shortcodes"], "tag", "demo_direct")["attributes_read_directly"], json!(["id", "sku"]));
    // widgets
    let w = find(&m["widgets"]["classes"], "class", "Demo_Widget");
    assert_eq!(w["id_base"], "demo_widget");
    assert_eq!(w["registered"], true);
    // REST
    let rates = find(&m["rest"], "route", "/rates");
    assert_eq!(rates["endpoints"][0]["public"], true);
    assert_eq!(find(&m["rest"], "route", "/open")["endpoints"][0]["public"], true);
    let admin = find(&m["rest"], "route", "/admin");
    assert_eq!(admin["endpoints"][0]["permission_missing"], true);
    // AJAX
    let save = find(&m["ajax"], "action", "demo_save");
    assert_eq!(save["nonce_check"], "none");
    assert_eq!(save["capability_check"], "none");
    assert!(save["writes"].as_array().unwrap().iter().any(|w| w == "update_option"));
    assert!(save["writes"].as_array().unwrap().iter().any(|w| w == "post_meta:update"), "helper writes are reached through the call graph");
    let safe = find(&m["ajax"], "action", "demo_safe");
    assert_eq!(safe["nonce_check"], "direct");
    assert_eq!(safe["capability_check"], "direct");
    assert_eq!(find(&m["ajax"], "action", "demo_price")["nopriv"], true);
    // cron
    assert_eq!(find(&m["cron"]["events"], "op", "schedule_recurring")["recurrence"], "demo_hourly");
    assert_eq!(find(&m["cron"]["events"], "op", "schedule_recurring")["handlers"][0]["resolved"], "Demo::sync");
    assert_eq!(m["cron"]["intervals"][0]["name"], "demo_hourly");
    assert_eq!(m["cron"]["intervals"][0]["interval"], 3600);
    // transients
    assert_eq!(find(&m["transients"], "key", "demo_rates")["expirations"][0]["expr"], "HOUR_IN_SECONDS");
    // database
    let t = &m["database"]["tables"][0];
    assert_eq!(t["resolved_name"], "{prefix}demo_log");
    assert_eq!(t["columns"][1]["wprust_type"], "decimal");
    let raw = find(&m["database"]["queries"], "sql_kind", "raw_interpolated");
    assert_eq!(raw["tables"][0], "{prefix}demo_log");
    let prepared = find(&m["database"]["queries"], "sql_kind", "prepared");
    assert_eq!(prepared["tables"][0], "{prefix}demo_log", "{{$this->table}} resolved through the class property");
    // assets
    assert_eq!(m["assets"]["scripts"][0]["handle"], "demo-js");
    assert_eq!(m["assets"]["scripts"][0]["deps"], json!(["jquery"]));
    assert_eq!(m["assets"]["scripts"][0]["entry_hooks"], json!(["init"]));
    assert_eq!(m["assets"]["localized"][0]["keys"], json!(["ajax", "nonce"]));
    // dependencies
    assert_eq!(m["dependencies"]["woocommerce"]["required"], true);
    assert!(m["dependencies"]["detected_plugins"].as_array().unwrap().iter().any(|d| d["plugin"] == "WooCommerce"));
    // external
    assert_eq!(m["external"]["calls"][0]["host"], "api.example-rates.com");
    // security
    let f = m["security"]["findings"].as_array().unwrap();
    assert!(f.iter().any(|x| x["kind"] == "ajax_without_nonce" && x["where"] == "demo_save" && x["severity"] == "high"));
    assert!(f.iter().any(|x| x["kind"] == "ajax_without_capability" && x["where"] == "demo_save"));
    assert!(f.iter().any(|x| x["kind"] == "sql_raw_interpolated" && x["severity"] == "high"));
    assert!(f.iter().any(|x| x["kind"] == "rest_permission_missing"));
    assert!(f.iter().any(|x| x["kind"] == "dangerous_eval"));
    assert_eq!(m["security"]["capabilities_checked"]["manage_woocommerce"], 1);
    // call graph
    let save_fn = &m["call_graph"]["functions"]["Demo::save"];
    assert_eq!(save_fn["calls"], json!(["Demo::helper"]));
    assert_eq!(save_fn["hooks"], json!(["wp_ajax_demo_save"]));
    // parse errors are recorded, analysis continues
    assert_eq!(m["parse_errors"].as_array().unwrap().len(), 1);
    assert!(m["call_graph"]["functions"].get("ok").is_some());
}

#[test]
fn theme_is_detected() {
    let m = run(&[
        ("style.css", "/*\nTheme Name: Demo Theme\nVersion: 1.0\nText Domain: demo-theme\n*/"),
        ("functions.php", "<?php add_action('after_setup_theme', function(){ register_nav_menus(array('primary' => 'Primary')); add_theme_support('post-thumbnails'); add_image_size('card', 300, 200, true); });"),
        ("single.php", "<?php get_header(); get_template_part('parts/content', 'single'); get_footer();"),
    ]);
    assert_eq!(m["meta"]["kind"], "theme");
    assert_eq!(m["meta"]["header"]["name"], "Demo Theme");
    let tf = m["theme"]["template_files"].as_array().unwrap();
    assert!(tf.contains(&json!("single.php")) && tf.contains(&json!("functions.php")));
    let calls = &m["theme"]["calls"];
    assert_eq!(find(calls, "kind", "nav_menus")["value"]["primary"], "Primary");
    assert_eq!(find(calls, "kind", "template_load")["fn"], "get_header");
}

#[test]
fn dynamic_hook_names_and_wc_settings_arrays() {
    let code = r#"<?php
    foreach ( array( 'a', 'b' ) as $act ) { add_action( 'wp_ajax_x_' . $act, 'x_handler' ); }
    function x_handler() { $o = get_option( 'x_list', array() ); foreach ( get_option( 'x_list' ) as $v ) {} }
    function x_settings() { return array( array( 'id' => 'x_enabled', 'type' => 'checkbox', 'title' => 'Enable', 'default' => 'yes' ) ); }
    $u = unserialize( $_COOKIE['x'] );
    "#;
    let m = run(&[("x.php", code)]);
    let h = &m["hooks"]["registered"][0];
    assert_eq!(h["hook"], "wp_ajax_x_{$act}");
    assert_eq!(h["dynamic"], true);
    assert_eq!(find(&m["options"]["keys"], "key", "x_list")["wprust_type"], "json");
    assert_eq!(m["options"]["settings_fields_arrays"][0]["id"], "x_enabled");
    assert_eq!(find(&m["security"]["dangerous"], "fn", "unserialize")["severity"], "high");
}
