use std::path::PathBuf;

/// Real rule JSON extracted from the local pholix.db
const TEST_RULE_JSON: &str = r#"{
    "id": "tvbox_sp_c9dcbf3f",
    "source": {
        "name": "天天┃高峰期用不了就点我换源或者搜索",
        "base_url": "",
        "content_type": "Video",
        "icon": null,
        "description": "TVBox JAR Spider: csp_TTian",
        "group": null,
        "enabled": true,
        "origin_format": "tvbox_jar_spider",
        "categories": null,
        "tabs": null
    },
    "fetch": {
        "method": "http",
        "headers": null,
        "user_agent": null,
        "encoding": null,
        "timeout": null
    },
    "auth": null,
    "extraction": {
        "browse_url": null,
        "detail_url": null,
        "browse": null,
        "detail": null,
        "search": null,
        "chapters": null,
        "content": null
    },
    "search": {
        "url_template": "",
        "method": null,
        "body": null,
        "charset": null,
        "headers": null
    },
    "pagination": null,
    "script": {
        "file": "http://cdn.qiaoji8.com/fix260214.jar",
        "inline": null,
        "spider_ext": "7lj763gg0939791h1l3888jig44gi291li",
        "spider_class": "csp_TTian"
    }
}"#;

#[tokio::test]
async fn test_jar_spider_home() {
    // Init tracing for debug output
    let _ = tracing_subscriber::fmt()
        .with_env_filter("debug")
        .with_test_writer()
        .try_init();

    let rule: pholix_lib::models::rule::Rule =
        serde_json::from_str(TEST_RULE_JSON).expect("Failed to parse test rule JSON");

    // Bridge JAR is in vendor/
    let bridge_jar = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("vendor/tvbox-bridge.jar");
    assert!(
        bridge_jar.exists(),
        "Bridge JAR not found at {:?}",
        bridge_jar
    );

    // Use a temp dir as app_data_dir
    let tmp_dir = std::env::temp_dir().join("pholix_jar_spider_test");
    std::fs::create_dir_all(&tmp_dir).unwrap();

    let runtime = pholix_lib::rule_system::jar_spider::JarSpiderRuntime::new(bridge_jar, &tmp_dir)
        .expect("Failed to create JarSpiderRuntime");

    assert!(runtime.is_available(), "JRE should be available");

    println!("=== Calling execute_home ===");
    match runtime.execute_home(&rule).await {
        Ok((categories, items)) => {
            println!(
                "Categories ({}): {:?}",
                categories.len(),
                categories.iter().map(|c| &c.name).collect::<Vec<_>>()
            );
            println!(
                "Items ({}): {:?}",
                items.len(),
                items.iter().take(3).map(|i| &i.title).collect::<Vec<_>>()
            );
            assert!(
                !categories.is_empty() || !items.is_empty(),
                "Should return some data"
            );
        }
        Err(e) => {
            eprintln!("execute_home failed: {:?}", e);
            panic!("execute_home should succeed: {}", e);
        }
    }
}
