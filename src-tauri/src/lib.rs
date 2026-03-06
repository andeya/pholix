mod commands;
mod engine;
pub mod error;
pub mod models;
mod rule_compat;
pub mod rule_system;
mod storage;
mod webdav;

use std::collections::HashMap;
use std::sync::Arc;

use tokio::sync::RwLock;
use tracing_subscriber::{fmt, EnvFilter};

fn init_logging() {
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("pholix_lib=debug,sqlx=warn,reqwest=info"));

    fmt()
        .with_env_filter(filter)
        .with_timer(tracing_subscriber::fmt::time::ChronoLocal::rfc_3339())
        .with_target(true)
        .with_thread_ids(false)
        .with_file(true)
        .with_line_number(true)
        .init();
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    init_logging();
    tracing::info!("Pholix starting...");

    tauri::Builder::default()
        .plugin(tauri_plugin_store::Builder::default().build())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_fs::init())
        .plugin(tauri_plugin_shell::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .setup(|app| {
            let app_handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                setup_app_state(app_handle).await;
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            // Browse
            commands::browse::list_content,
            commands::browse::get_categories,
            commands::browse::get_tabs,
            // Detail
            commands::detail::get_detail,
            // Reader
            commands::reader::get_chapter,
            commands::reader::get_video_url,
            commands::reader::get_images,
            commands::reader::get_article_content,
            commands::reader::get_track_url,
            // Search
            commands::search::search,
            // Bookshelf & History
            commands::bookshelf::list_bookshelf,
            commands::bookshelf::add_to_bookshelf,
            commands::bookshelf::remove_from_bookshelf,
            commands::bookshelf::clear_bookshelf,
            commands::bookshelf::list_history,
            commands::bookshelf::clear_history,
            commands::bookshelf::delete_history_items,
            commands::bookshelf::save_progress,
            commands::bookshelf::get_progress,
            // Rule management
            commands::rule::list_rules,
            commands::rule::get_rule,
            commands::rule::create_rule,
            commands::rule::update_rule,
            commands::rule::delete_rules,
            commands::rule::toggle_rule_enabled,
            commands::rule::import_rules,
            commands::rule::import_rules_from_file,
            commands::rule::import_rules_from_url,
            commands::rule::export_rules,
            commands::rule::export_rules_to_file,
            commands::rule::find_duplicate_rules,
            commands::rule::resolve_duplicates,
            commands::rule::check_rules_health,
            // Rule IDE
            commands::rule_ide::fetch_page,
            commands::rule_ide::test_extraction,
            // Proxy
            commands::proxy::get_proxy_port,
            // Settings
            commands::settings::get_cache_stats,
            commands::settings::clear_content_cache,
            commands::settings::list_search_history,
            commands::settings::clear_search_history,
            commands::settings::clear_browse_history,
            // Backup
            commands::backup::create_local_backup,
            commands::backup::restore_local_backup,
            // Subscriptions
            commands::subscription::list_subscriptions,
            commands::subscription::add_subscription,
            commands::subscription::remove_subscription,
            commands::subscription::refresh_subscription,
            commands::subscription::refresh_all_subscriptions,
            // WebDAV
            commands::webdav::webdav_test_connection,
            commands::webdav::webdav_backup,
            commands::webdav::webdav_list_backups,
            commands::webdav::webdav_restore,
        ])
        .run(tauri::generate_context!())
        .unwrap_or_else(|e| {
            tracing::error!(error = %e, "Failed to run pholix application");
            eprintln!("Fatal: failed to run pholix application: {e}");
            std::process::exit(1);
        });
}

async fn setup_app_state(app_handle: tauri::AppHandle) {
    let app_dir = match app_handle.path().app_data_dir() {
        Ok(dir) => dir,
        Err(e) => {
            tracing::error!(error = %e, "Failed to get app data dir");
            return;
        }
    };
    if let Err(e) = std::fs::create_dir_all(&app_dir) {
        tracing::warn!(error = %e, path = %app_dir.display(), "Failed to create app data directory");
    }
    let db_path = format!("sqlite:{}", app_dir.join("pholix.db").display());

    match storage::db::Database::new(&db_path).await {
        Ok(db) => {
            match storage::queries::cleanup_expired_cookies(db.pool()).await {
                Ok(count) if count > 0 => tracing::info!(count, "Cleaned up expired cookies"),
                _ => {}
            }
            commands::subscription::auto_refresh_stale(&db).await;
            app_handle.manage(db);
            tracing::info!("Database ready");
        }
        Err(e) => {
            tracing::error!(error = %e, "Failed to initialize database — data features will be unavailable");
        }
    }

    match engine::CrawlEngine::new(10, 3) {
        Ok((crawl_engine, _webview_rx)) => {
            let crawl_arc = Arc::new(crawl_engine);
            app_handle.manage(crawl_arc.clone());
            tracing::info!("Crawl engine ready");

            match rule_system::spider::SpiderRuntime::new(crawl_arc, &app_dir) {
                Ok(spider) => {
                    app_handle.manage(Arc::new(spider));
                    tracing::info!("Spider runtime ready");
                }
                Err(e) => {
                    tracing::error!(error = %e, "Failed to initialize spider runtime");
                }
            }

            let bridge_jar = app_dir.join("vendor").join("tvbox-bridge.jar");
            {
                let vendor_dir = app_dir.join("vendor");
                if let Err(e) = std::fs::create_dir_all(&vendor_dir) {
                    tracing::warn!(error = %e, "Failed to create vendor directory");
                }
                let embedded = include_bytes!("../vendor/tvbox-bridge.jar");
                let needs_update = match std::fs::read(&bridge_jar) {
                    Ok(existing) => existing != embedded.as_slice(),
                    Err(_) => true,
                };
                if needs_update {
                    if let Err(e) = std::fs::write(&bridge_jar, embedded) {
                        tracing::error!(error = %e, "Failed to write tvbox-bridge.jar");
                    } else {
                        tracing::info!(
                            size = embedded.len(),
                            "Bridge JAR updated (content changed)"
                        );
                    }
                }
            }
            match rule_system::jar_spider::JarSpiderRuntime::new(bridge_jar, &app_dir) {
                Ok(jar_spider) => {
                    app_handle.manage(Arc::new(jar_spider));
                    tracing::info!("JAR Spider runtime ready");
                }
                Err(e) => {
                    tracing::warn!(error = %e, "Failed to initialize JAR spider runtime — JAR spider sources will be unavailable");
                }
            }
        }
        Err(e) => {
            tracing::error!(error = %e, "Failed to initialize crawl engine — content fetching will be unavailable");
        }
    }

    app_handle.manage(commands::browse::BrowseThrottle::new());

    let source_configs = Arc::new(RwLock::new(HashMap::new()));
    match engine::image_proxy::MediaProxy::start(source_configs).await {
        Ok(proxy) => {
            let port = proxy.port();
            app_handle.manage(Arc::new(proxy));
            app_handle.manage(MediaProxyPort(port));
            tracing::info!(port, "Media proxy ready");
        }
        Err(e) => {
            tracing::error!(error = %e, "Failed to start media proxy");
        }
    }
}

pub struct MediaProxyPort(pub u16);

use tauri::Manager;
