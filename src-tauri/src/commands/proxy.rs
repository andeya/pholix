use crate::MediaProxyPort;

#[tauri::command]
pub fn get_proxy_port(port: tauri::State<'_, MediaProxyPort>) -> u16 {
    port.0
}
