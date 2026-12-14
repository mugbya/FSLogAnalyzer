//! IP 采集与使用统计上报：公网 IP 多源探测 + 归属地降级 + 定时批量上报（失败本地缓存补发）
use crate::license_client::{self, LICENSE_PROJECT};
use chrono::{Local, Timelike};
use serde::{Deserialize, Serialize};
use std::net::IpAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use sysinfo::System;

const REPORT_URL: &str = "http://162.14.99.144:8080/api/license/report";
const MAX_PENDING_REPORTS: usize = 100;
const GEOLOCATION_BUDGET: Duration = Duration::from_secs(15);
const GEOLOCATION_REQUEST_TIMEOUT: Duration = Duration::from_secs(2);
const PUBLIC_IP_PROVIDERS: [(&str, &str); 3] = [
    ("checkip.amazonaws.com", "https://checkip.amazonaws.com"),
    ("icanhazip.com", "https://icanhazip.com"),
    ("ident.me", "https://ident.me"),
];
const GEOLOCATION_PROVIDERS: [&str; 6] = [
    "vore.top",
    "geojs.io",
    "freeipapi.com",
    "db-ip.com",
    "ipinfo.io",
    "ipapi.co",
];

#[derive(Debug, Deserialize, Serialize)]
struct UsageReport {
    machine_code: String,
    project: String,
    public_ip: String,
    country: String,
    region: String,
    city: String,
    app_version: String,
    os_name: String,
    os_version: String,
}

#[derive(Debug, Deserialize)]
struct IpWhoInfo {
    #[serde(default)]
    success: bool,
    #[serde(default)]
    ip: String,
    #[serde(default)]
    country: String,
    #[serde(default)]
    region: String,
    #[serde(default)]
    city: String,
}

#[derive(Debug, Deserialize)]
struct IpApiInfo {
    #[serde(default)]
    ip: String,
    #[serde(default)]
    country_name: String,
    #[serde(default)]
    region: String,
    #[serde(default)]
    city: String,
    #[serde(default)]
    error: bool,
}

#[derive(Debug, Deserialize)]
struct GeoJsInfo {
    #[serde(default)]
    ip: String,
    #[serde(default)]
    country: String,
    #[serde(default)]
    region: String,
    #[serde(default)]
    city: String,
}

#[derive(Debug, Deserialize)]
struct FreeIpApiInfo {
    #[serde(default, rename = "ipAddress")]
    ip_address: String,
    #[serde(default, rename = "countryName")]
    country_name: String,
    #[serde(default, rename = "regionName")]
    region_name: String,
    #[serde(default, rename = "cityName")]
    city_name: String,
}

#[derive(Debug, Deserialize)]
struct DbIpInfo {
    #[serde(default, rename = "ipAddress")]
    ip_address: String,
    #[serde(default, rename = "countryName")]
    country_name: String,
    #[serde(default, rename = "stateProv")]
    state_prov: String,
    #[serde(default)]
    city: String,
}

#[derive(Debug, Deserialize)]
struct IpInfoIoInfo {
    #[serde(default)]
    ip: String,
    #[serde(default)]
    country: String,
    #[serde(default)]
    region: String,
    #[serde(default)]
    city: String,
}

#[derive(Debug, Default, Deserialize)]
struct VoreResponse {
    #[serde(default)]
    code: i64,
    #[serde(default)]
    ipinfo: VoreIpInfo,
    #[serde(default)]
    ipdata: VoreIpData,
}

#[derive(Debug, Default, Deserialize)]
struct VoreIpInfo {
    #[serde(default)]
    text: String,
}

#[derive(Debug, Default, Deserialize)]
struct VoreIpData {
    #[serde(default)]
    info1: String,
    #[serde(default)]
    info2: String,
    #[serde(default)]
    info3: String,
}

#[derive(Debug, Clone, Serialize)]
struct ProviderDiagnostic {
    provider: String,
    status: String,
    detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Location {
    country: String,
    region: String,
    city: String,
}

impl Location {
    fn is_useful(&self) -> bool {
        [
            self.country.as_str(),
            self.region.as_str(),
            self.city.as_str(),
        ]
        .iter()
        .any(|value| !value.trim().is_empty() && !value.eq_ignore_ascii_case("unknown"))
    }

    /// 是否包含省份/地区字段（部分服务只返回国家和城市）。
    fn has_region(&self) -> bool {
        !self.region.trim().is_empty() && !self.region.eq_ignore_ascii_case("unknown")
    }
}

/// 没有单独省份字段的广域市：城市本身即一级行政区，可用城市名补全省份。
const METRO_CITY_REGIONS: &[&str] = &[
    "seoul", "incheon", "busan", "daegu", "daejeon", "gwangju", "ulsan", "sejong",
];

fn fill_missing_region(location: Location) -> Location {
    if !location.has_region()
        && METRO_CITY_REGIONS.contains(&location.city.trim().to_ascii_lowercase().as_str())
    {
        return Location {
            region: location.city.clone(),
            ..location
        };
    }
    location
}

fn pending_path(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    use tauri::Manager;
    let dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
    Ok(dir.join("usage_pending.json"))
}

fn load_pending(app: &tauri::AppHandle) -> Vec<UsageReport> {
    let Ok(path) = pending_path(app) else {
        return Vec::new();
    };
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

fn save_pending(app: &tauri::AppHandle, reports: &[UsageReport]) {
    let Ok(path) = pending_path(app) else { return };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(text) = serde_json::to_string(reports) {
        let _ = std::fs::write(path, text);
    }
}

fn collect_usage_info(machine_code: String) -> UsageReport {
    let mut public_ip = "unknown".to_string();
    let mut location = Location {
        country: "unknown".to_string(),
        region: "unknown".to_string(),
        city: "unknown".to_string(),
    };
    let mut providers = Vec::new();

    match build_geolocation_client() {
        Ok(client) => {
            let deadline = Instant::now() + GEOLOCATION_BUDGET;
            let mut ipwho_initial_failure: Option<String> = None;
            let mut location_complete = false;
            let ipwho_result = if let Some(timeout) = effective_timeout(deadline) {
                lookup_ipwho_is(&client, "https://ipwho.is/?lang=zh-CN", timeout)
            } else {
                Err("查询预算已耗尽".to_string())
            };
            match ipwho_result {
                Ok((ip, found_location)) => {
                    public_ip = ip;
                    location_complete = found_location.has_region();
                    location = found_location;
                    providers.push(provider_status(
                        "ipwho.is",
                        if location_complete {
                            "成功"
                        } else {
                            "部分成功"
                        },
                        if location_complete {
                            "获取到公网 IP 和初始定位结果"
                        } else {
                            "获取到公网 IP，但缺少省份字段"
                        },
                    ));
                }
                Err(detail) => {
                    providers.push(provider_status("ipwho.is", "失败", &detail));
                    ipwho_initial_failure = Some(detail);
                }
            }

            if public_ip == "unknown" {
                let (resolved_ip, ip_diagnostics) =
                    try_public_ip_providers(&PUBLIC_IP_PROVIDERS, |endpoint| {
                        let remaining = effective_timeout(deadline)
                            .ok_or_else(|| "查询预算已耗尽".to_string())?;
                        lookup_public_ip(&client, endpoint, remaining)
                    });
                if let Some(ip) = resolved_ip {
                    public_ip = ip;
                }
                providers.extend(ip_diagnostics);
            }

            if public_ip.parse::<IpAddr>().is_ok() && !location_complete {
                if location.is_useful() {
                    // 首轮已有国家/城市但缺省份，重复请求大概率同样缺省份，直接换其他地点服务。
                    providers.push(provider_status(
                        "ipwho.is 地点查询",
                        "跳过",
                        "首轮结果缺少省份字段，不再重复请求该服务",
                    ));
                } else if ipwho_initial_failure.is_some() {
                    providers.push(provider_status(
                        "ipwho.is 地点查询",
                        "跳过",
                        "本轮首次查询失败，不再重复请求该服务",
                    ));
                } else if let Some(timeout) = effective_timeout(deadline) {
                    match lookup_ipwho_is_location(&client, &public_ip, timeout) {
                        Ok(found_location) => {
                            location_complete = found_location.has_region();
                            location = found_location;
                            providers.push(provider_status("ipwho.is", "成功", "地点查询成功"));
                        }
                        Err(detail) => providers.push(provider_status("ipwho.is", "失败", &detail)),
                    }
                } else {
                    providers.push(provider_status(
                        "ipwho.is 地点查询",
                        "跳过",
                        "查询预算已耗尽",
                    ));
                }
                if !location_complete {
                    let (found_location, geo_diagnostics) = try_geolocation_providers(
                        &GEOLOCATION_PROVIDERS,
                        deadline,
                        |name, timeout| match name {
                            "vore.top" => lookup_vore(&client, &public_ip, timeout),
                            "geojs.io" => lookup_geojs(&client, &public_ip, timeout),
                            "freeipapi.com" => lookup_freeipapi(&client, &public_ip, timeout),
                            "db-ip.com" => lookup_dbip(&client, &public_ip, timeout),
                            "ipinfo.io" => lookup_ipinfo(&client, &public_ip, timeout),
                            "ipapi.co" => lookup_ipapi(&client, &public_ip, timeout),
                            _ => Err("未知地点服务".to_string()),
                        },
                    );
                    if let Some(found_location) = found_location {
                        // 优先采信带省份的完整结果；只有当前毫无可用地点时才接受部分结果。
                        if found_location.has_region() || !location.is_useful() {
                            location = found_location;
                        }
                    }
                    providers.extend(geo_diagnostics);
                }
            } else if public_ip.parse::<IpAddr>().is_err() {
                providers.push(provider_status(
                    "geolocation",
                    "跳过",
                    "未获取到有效公网 IP，无法继续查询地点",
                ));
            }
        }
        Err(error) => providers.push(provider_status("HTTP client", "失败", &error)),
    }

    location = fill_missing_region(location);
    location = localize_location(location);

    for provider in &providers {
        eprintln!(
            "usage report provider {}: {} ({})",
            provider.provider, provider.status, provider.detail
        );
    }
    eprintln!(
        "usage report IP: {}, location={}/{}/{}",
        public_ip, location.country, location.region, location.city
    );

    UsageReport {
        machine_code,
        project: LICENSE_PROJECT.to_string(),
        public_ip,
        country: location.country,
        region: location.region,
        city: location.city,
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        os_name: System::name().unwrap_or_else(|| "Unknown".to_string()),
        os_version: System::os_version().unwrap_or_else(|| "Unknown".to_string()),
    }
}

fn build_geolocation_client() -> Result<reqwest::blocking::Client, String> {
    reqwest::blocking::Client::builder()
        .connect_timeout(Duration::from_secs(1))
        .timeout(GEOLOCATION_REQUEST_TIMEOUT)
        .build()
        .map_err(|_| "创建网络客户端失败".to_string())
}

fn provider_status(provider: &str, status: &str, detail: &str) -> ProviderDiagnostic {
    ProviderDiagnostic {
        provider: provider.to_string(),
        status: status.to_string(),
        detail: detail.to_string(),
    }
}

fn remaining_budget(deadline: Instant) -> Option<Duration> {
    deadline
        .checked_duration_since(Instant::now())
        .filter(|remaining| !remaining.is_zero())
}

fn try_public_ip_providers<F>(
    providers: &[(&str, &str)],
    mut lookup: F,
) -> (Option<String>, Vec<ProviderDiagnostic>)
where
    F: FnMut(&str) -> Result<String, String>,
{
    let mut diagnostics = Vec::new();
    for (name, endpoint) in providers {
        match lookup(endpoint) {
            Ok(ip) => {
                diagnostics.push(provider_status(name, "成功", "获取到公网 IP"));
                return (Some(ip), diagnostics);
            }
            Err(detail) => diagnostics.push(provider_status(name, "失败", &detail)),
        }
    }
    (None, diagnostics)
}

fn effective_timeout(deadline: Instant) -> Option<Duration> {
    remaining_budget(deadline).map(|remaining| remaining.min(GEOLOCATION_REQUEST_TIMEOUT))
}

fn try_geolocation_providers<F>(
    providers: &[&str],
    deadline: Instant,
    mut lookup: F,
) -> (Option<Location>, Vec<ProviderDiagnostic>)
where
    F: FnMut(&str, Duration) -> Result<Location, String>,
{
    let mut diagnostics = Vec::new();
    let mut best_effort: Option<Location> = None;
    for name in providers {
        let Some(timeout) = effective_timeout(deadline) else {
            diagnostics.push(provider_status(name, "跳过", "查询预算已耗尽"));
            continue;
        };
        match lookup(name, timeout) {
            Ok(location) => {
                if location.has_region() {
                    diagnostics.push(provider_status(name, "成功", "地点查询成功"));
                    return (Some(location), diagnostics);
                }
                // 只返回国家/城市、缺少省份的部分结果：先记为备选，继续尝试其他服务补全。
                if best_effort.is_none() {
                    diagnostics.push(provider_status(
                        name,
                        "部分成功",
                        "缺少省份字段，已记为备选并继续尝试其他服务",
                    ));
                    best_effort = Some(location);
                } else {
                    diagnostics.push(provider_status(
                        name,
                        "部分成功",
                        "缺少省份字段，已有备选结果",
                    ));
                }
            }
            Err(detail) => diagnostics.push(provider_status(name, "失败", &detail)),
        }
    }
    (best_effort, diagnostics)
}

fn fetch_json<T: serde::de::DeserializeOwned>(
    client: &reqwest::blocking::Client,
    url: &str,
    timeout: Duration,
) -> Result<T, String> {
    let response = client
        .get(url)
        .timeout(timeout)
        .send()
        .map_err(|error| request_error(&error))?;
    if !response.status().is_success() {
        return Err(format!("HTTP {}", response.status()));
    }
    response
        .json::<T>()
        .map_err(|_| "JSON 响应格式异常".to_string())
}

fn invalid_location_error() -> String {
    "服务返回错误、IP 不匹配或地点为空".to_string()
}

fn lookup_public_ip(
    client: &reqwest::blocking::Client,
    endpoint: &str,
    timeout: Duration,
) -> Result<String, String> {
    let response = client
        .get(endpoint)
        .timeout(timeout)
        .send()
        .map_err(|error| request_error(&error))?;
    if !response.status().is_success() {
        return Err(format!("HTTP {}", response.status()));
    }
    let text = response.text().map_err(|error| request_error(&error))?;
    text.trim()
        .parse::<IpAddr>()
        .map(|ip| ip.to_string())
        .map_err(|_| "响应内容不是有效 IP".to_string())
}

fn lookup_ipwho_is(
    client: &reqwest::blocking::Client,
    url: &str,
    timeout: Duration,
) -> Result<(String, Location), String> {
    let response = client
        .get(url)
        .timeout(timeout)
        .send()
        .map_err(|error| request_error(&error))?;
    if !response.status().is_success() {
        return Err(format!("HTTP {}", response.status()));
    }
    let info = response
        .json::<IpWhoInfo>()
        .map_err(|_| "JSON 响应格式异常".to_string())?;
    if !info.success {
        return Err("服务返回 success=false".to_string());
    }
    let ip = info
        .ip
        .trim()
        .parse::<IpAddr>()
        .map_err(|_| "服务返回的 IP 无效".to_string())?
        .to_string();
    let location = Location {
        country: non_empty(info.country),
        region: non_empty(info.region),
        city: non_empty(info.city),
    };
    Ok((ip, location))
}

fn request_error(error: &reqwest::Error) -> String {
    if error.is_timeout() {
        "请求超时".to_string()
    } else if error.is_connect() {
        "连接失败（可能是 DNS、代理或网络不可达）".to_string()
    } else {
        "请求失败".to_string()
    }
}

fn lookup_ipwho_is_location(
    client: &reqwest::blocking::Client,
    ip: &str,
    timeout: Duration,
) -> Result<Location, String> {
    let response = client
        .get(format!("https://ipwho.is/{ip}?lang=zh-CN"))
        .timeout(timeout)
        .send()
        .map_err(|error| request_error(&error))?;
    if !response.status().is_success() {
        return Err(format!("HTTP {}", response.status()));
    }
    let info = response
        .json::<IpWhoInfo>()
        .map_err(|_| "JSON 响应格式异常".to_string())?;
    location_from_ipwho(info, ip).ok_or_else(|| "服务返回错误、IP 不匹配或地点为空".to_string())
}

fn location_from_ipwho(info: IpWhoInfo, expected_ip: &str) -> Option<Location> {
    if !info.success || info.ip.trim().parse::<IpAddr>().ok()?.to_string() != expected_ip {
        return None;
    }
    let location = Location {
        country: non_empty(info.country),
        region: non_empty(info.region),
        city: non_empty(info.city),
    };
    location.is_useful().then_some(location)
}

fn lookup_geojs(
    client: &reqwest::blocking::Client,
    ip: &str,
    timeout: Duration,
) -> Result<Location, String> {
    let info: GeoJsInfo = fetch_json(
        client,
        &format!("https://get.geojs.io/v1/ip/geo/{ip}.json"),
        timeout,
    )?;
    location_from_geojs(info, ip).ok_or_else(invalid_location_error)
}

fn location_from_geojs(info: GeoJsInfo, expected_ip: &str) -> Option<Location> {
    if info.ip.trim().parse::<IpAddr>().ok()?.to_string() != expected_ip {
        return None;
    }
    let location = Location {
        country: non_empty(info.country),
        region: non_empty(info.region),
        city: non_empty(info.city),
    };
    location.is_useful().then_some(location)
}

fn lookup_freeipapi(
    client: &reqwest::blocking::Client,
    ip: &str,
    timeout: Duration,
) -> Result<Location, String> {
    let info: FreeIpApiInfo = fetch_json(
        client,
        &format!("https://free.freeipapi.com/api/v1/json/{ip}"),
        timeout,
    )?;
    location_from_freeipapi(info, ip).ok_or_else(invalid_location_error)
}

fn location_from_freeipapi(info: FreeIpApiInfo, expected_ip: &str) -> Option<Location> {
    if info.ip_address.trim().parse::<IpAddr>().ok()?.to_string() != expected_ip {
        return None;
    }
    let location = Location {
        country: non_empty(info.country_name),
        region: non_empty(info.region_name),
        city: non_empty(info.city_name),
    };
    location.is_useful().then_some(location)
}

fn lookup_dbip(
    client: &reqwest::blocking::Client,
    ip: &str,
    timeout: Duration,
) -> Result<Location, String> {
    let info: DbIpInfo = fetch_json(
        client,
        &format!("https://api.db-ip.com/v2/free/{ip}"),
        timeout,
    )?;
    location_from_dbip(info, ip).ok_or_else(invalid_location_error)
}

fn location_from_dbip(info: DbIpInfo, expected_ip: &str) -> Option<Location> {
    if info.ip_address.trim().parse::<IpAddr>().ok()?.to_string() != expected_ip {
        return None;
    }
    let location = Location {
        country: non_empty(info.country_name),
        region: non_empty(info.state_prov),
        city: non_empty(info.city),
    };
    location.is_useful().then_some(location)
}

fn lookup_ipinfo(
    client: &reqwest::blocking::Client,
    ip: &str,
    timeout: Duration,
) -> Result<Location, String> {
    let info: IpInfoIoInfo = fetch_json(client, &format!("https://ipinfo.io/{ip}/json"), timeout)?;
    location_from_ipinfo(info, ip).ok_or_else(invalid_location_error)
}

fn location_from_ipinfo(info: IpInfoIoInfo, expected_ip: &str) -> Option<Location> {
    if info.ip.trim().parse::<IpAddr>().ok()?.to_string() != expected_ip {
        return None;
    }
    let location = Location {
        country: non_empty(info.country),
        region: non_empty(info.region),
        city: non_empty(info.city),
    };
    location.is_useful().then_some(location)
}

fn lookup_ipapi(
    client: &reqwest::blocking::Client,
    ip: &str,
    timeout: Duration,
) -> Result<Location, String> {
    let response = client
        .get(format!("https://ipapi.co/{ip}/json/"))
        .timeout(timeout)
        .send()
        .map_err(|error| request_error(&error))?;
    if !response.status().is_success() {
        return Err(format!("HTTP {}", response.status()));
    }
    let info = response
        .json::<IpApiInfo>()
        .map_err(|_| "JSON 响应格式异常".to_string())?;
    location_from_ipapi(info, ip).ok_or_else(|| "服务返回错误、IP 不匹配或地点为空".to_string())
}

fn location_from_ipapi(info: IpApiInfo, expected_ip: &str) -> Option<Location> {
    if info.error || info.ip.trim().parse::<IpAddr>().ok()?.to_string() != expected_ip {
        return None;
    }
    let location = Location {
        country: non_empty(info.country_name),
        region: non_empty(info.region),
        city: non_empty(info.city),
    };
    location.is_useful().then_some(location)
}

fn lookup_vore(
    client: &reqwest::blocking::Client,
    ip: &str,
    timeout: Duration,
) -> Result<Location, String> {
    let response: VoreResponse = fetch_json(
        client,
        &format!("https://api.vore.top/api/IPdata?ip={ip}"),
        timeout,
    )?;
    location_from_vore(response, ip).ok_or_else(invalid_location_error)
}

fn location_from_vore(response: VoreResponse, expected_ip: &str) -> Option<Location> {
    if response.code != 200 || response.ipinfo.text.trim() != expected_ip {
        return None;
    }
    let location = Location {
        country: non_empty(response.ipdata.info1),
        region: non_empty(response.ipdata.info2),
        city: non_empty(response.ipdata.info3),
    };
    location.is_useful().then_some(location)
}

/// 国内地点统一显示中文；国外地点保留服务返回的原文。
fn localize_location(location: Location) -> Location {
    let country = localize_country(&location.country);
    if !is_domestic_country(&country) {
        return Location {
            country,
            ..location
        };
    }
    Location {
        country,
        region: localize_region(&location.region),
        city: localize_city(&location.city),
    }
}

fn is_domestic_country(country: &str) -> bool {
    matches!(
        country,
        "中国" | "中国香港" | "中国澳门" | "中国台湾" | "香港" | "澳门" | "台湾"
    )
}

fn localize_country(value: &str) -> String {
    match value.trim().to_ascii_lowercase().as_str() {
        "china" | "china mainland" | "mainland china" | "people's republic of china" | "cn" => {
            "中国"
        }
        "hong kong" | "hong kong sar" | "hk" => "中国香港",
        "macau" | "macao" | "mo" => "中国澳门",
        "taiwan" | "taiwan, province of china" | "tw" => "中国台湾",
        _ => value.trim(),
    }
    .to_string()
}

fn localize_region(value: &str) -> String {
    let normalized = value.trim().to_ascii_lowercase();
    match normalized.as_str() {
        "beijing" => "北京",
        "shanghai" => "上海",
        "tianjin" => "天津",
        "chongqing" => "重庆",
        "guangdong" => "广东",
        "zhejiang" => "浙江",
        "jiangsu" => "江苏",
        "shandong" => "山东",
        "sichuan" => "四川",
        "hubei" => "湖北",
        "hunan" => "湖南",
        "henan" => "河南",
        "hebei" => "河北",
        "fujian" => "福建",
        "anhui" => "安徽",
        "jiangxi" => "江西",
        "shanxi" => "山西",
        "shaanxi" => "陕西",
        "liaoning" => "辽宁",
        "jilin" => "吉林",
        "heilongjiang" => "黑龙江",
        "yunnan" => "云南",
        "guizhou" => "贵州",
        "guangxi" => "广西",
        "hainan" => "海南",
        "gansu" => "甘肃",
        "qinghai" => "青海",
        "ningxia" => "宁夏",
        "xinjiang" => "新疆",
        "tibet" | "xizang" => "西藏",
        "inner mongolia" | "nei mongol" | "neimenggu" => "内蒙古",
        "hong kong" | "hong kong sar" => "香港",
        "kowloon" => "九龙",
        "new territories" => "新界",
        "hong kong island" => "香港岛",
        _ => value.trim(),
    }
    .to_string()
}

fn localize_city(value: &str) -> String {
    let normalized = value.trim().to_ascii_lowercase();
    match normalized.as_str() {
        "beijing" => "北京",
        "shanghai" => "上海",
        "tianjin" => "天津",
        "chongqing" => "重庆",
        "guangzhou" => "广州",
        "shenzhen" => "深圳",
        "hangzhou" => "杭州",
        "nanjing" => "南京",
        "suzhou" => "苏州",
        "wuxi" => "无锡",
        "ningbo" => "宁波",
        "wenzhou" => "温州",
        "chengdu" => "成都",
        "wuhan" => "武汉",
        "changsha" => "长沙",
        "zhengzhou" => "郑州",
        "jinan" => "济南",
        "qingdao" => "青岛",
        "yantai" => "烟台",
        "shenyang" => "沈阳",
        "dalian" => "大连",
        "harbin" => "哈尔滨",
        "changchun" => "长春",
        "kunming" => "昆明",
        "guiyang" => "贵阳",
        "nanning" => "南宁",
        "haikou" => "海口",
        "sanya" => "三亚",
        "xiamen" => "厦门",
        "fuzhou" => "福州",
        "quanzhou" => "泉州",
        "hefei" => "合肥",
        "nanchang" => "南昌",
        "taiyuan" => "太原",
        "shijiazhuang" => "石家庄",
        "lanzhou" => "兰州",
        "xining" => "西宁",
        "yinchuan" => "银川",
        "urumqi" => "乌鲁木齐",
        "lhasa" => "拉萨",
        "hohhot" => "呼和浩特",
        "xi'an" | "xian" => "西安",
        "dongguan" => "东莞",
        "foshan" => "佛山",
        "zhuhai" => "珠海",
        "zhongshan" => "中山",
        "huizhou" => "惠州",
        "shantou" => "汕头",
        "langfang" => "廊坊",
        "baoding" => "保定",
        "luoyang" => "洛阳",
        "xuzhou" => "徐州",
        "changzhou" => "常州",
        "nantong" => "南通",
        "shaoxing" => "绍兴",
        "jiaxing" => "嘉兴",
        "jinhua" => "金华",
        "taizhou" => "台州",
        "zhoushan" => "舟山",
        "hong kong" | "hong kong sar" => "香港",
        "kowloon" => "九龙",
        "macau" | "macao" => "澳门",
        "taipei" => "台北",
        "kaohsiung" => "高雄",
        "taichung" => "台中",
        _ => value.trim(),
    }
    .to_string()
}

fn non_empty(value: String) -> String {
    if value.trim().is_empty() {
        "unknown".to_string()
    } else {
        value.trim().to_string()
    }
}

async fn send_reports(reports: &[UsageReport]) -> Result<(), String> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|_| "创建上报客户端失败".to_string())?;
    let response = client
        .post(REPORT_URL)
        .json(&serde_json::json!({ "reports": reports }))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if response.status().is_success() {
        Ok(())
    } else {
        Err(format!("usage report returned {}", response.status()))
    }
}

fn check_and_report(app: &tauri::AppHandle) {
    let machine_code = match license_client::get_or_create_machine_code(app) {
        Ok(code) => code,
        Err(error) => {
            eprintln!("usage report machine code unavailable: {error}");
            return;
        }
    };
    let report = collect_usage_info(machine_code);

    let mut reports = load_pending(app);
    reports.push(report);
    if reports.len() > MAX_PENDING_REPORTS {
        reports.drain(..reports.len() - MAX_PENDING_REPORTS);
    }

    match tauri::async_runtime::block_on(send_reports(&reports)) {
        Ok(()) => {
            save_pending(app, &[]);
        }
        Err(error) => {
            eprintln!("usage report failed: {error}");
            save_pending(app, &reports);
        }
    }
}

pub fn start_report_timer(app: tauri::AppHandle) {
    std::thread::spawn(move || {
        let app = Arc::new(app);
        std::thread::sleep(Duration::from_secs(30));
        check_and_report(&app);

        loop {
            let now = Local::now();
            let next_noon = if now.hour() < 12 {
                now.date_naive().and_hms_opt(12, 0, 0).unwrap()
            } else {
                (now.date_naive() + chrono::Duration::days(1))
                    .and_hms_opt(12, 0, 0)
                    .unwrap()
            };
            let wait = (next_noon - now.naive_local()).num_seconds().max(1) as u64;
            std::thread::sleep(Duration::from_secs(wait));
            check_and_report(&app);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::{
        fill_missing_region, localize_location, location_from_dbip, location_from_freeipapi,
        location_from_geojs, location_from_ipapi, location_from_ipinfo, location_from_ipwho,
        location_from_vore, try_geolocation_providers, try_public_ip_providers, DbIpInfo,
        FreeIpApiInfo, GeoJsInfo, IpApiInfo, IpInfoIoInfo, IpWhoInfo, Location, VoreIpData,
        VoreIpInfo, VoreResponse, PUBLIC_IP_PROVIDERS,
    };
    use std::time::{Duration, Instant};

    #[test]
    fn maps_vore_chinese_response_and_localizes_domestic_locations() {
        let location = location_from_vore(
            VoreResponse {
                code: 200,
                ipinfo: VoreIpInfo {
                    text: "203.0.113.7".to_string(),
                },
                ipdata: VoreIpData {
                    info1: "中国".to_string(),
                    info2: "广东".to_string(),
                    info3: "深圳".to_string(),
                },
            },
            "203.0.113.7",
        );
        assert_eq!(
            location,
            Some(Location {
                country: "中国".to_string(),
                region: "广东".to_string(),
                city: "深圳".to_string(),
            })
        );

        let hong_kong = localize_location(Location {
            country: "Hong Kong".to_string(),
            region: "Hong Kong SAR".to_string(),
            city: "Kowloon".to_string(),
        });
        assert_eq!(
            hong_kong,
            Location {
                country: "中国香港".to_string(),
                region: "香港".to_string(),
                city: "九龙".to_string(),
            }
        );

        let mainland = localize_location(Location {
            country: "China".to_string(),
            region: "Guangdong".to_string(),
            city: "Shenzhen".to_string(),
        });
        assert_eq!(
            mainland,
            Location {
                country: "中国".to_string(),
                region: "广东".to_string(),
                city: "深圳".to_string(),
            }
        );

        let overseas = Location {
            country: "Japan".to_string(),
            region: "Tokyo".to_string(),
            city: "Tokyo".to_string(),
        };
        assert_eq!(localize_location(overseas.clone()), overseas);

        assert_eq!(
            localize_location(Location {
                country: "HK".to_string(),
                region: "unknown".to_string(),
                city: "Hong Kong".to_string(),
            }),
            Location {
                country: "中国香港".to_string(),
                region: "unknown".to_string(),
                city: "香港".to_string(),
            }
        );
    }

    #[test]
    fn maps_json_geolocation_providers() {
        assert_eq!(
            location_from_geojs(
                GeoJsInfo {
                    ip: "203.0.113.7".to_string(),
                    country: "Example Country".to_string(),
                    region: "Example Region".to_string(),
                    city: "Example City".to_string(),
                },
                "203.0.113.7",
            ),
            Some(Location {
                country: "Example Country".to_string(),
                region: "Example Region".to_string(),
                city: "Example City".to_string(),
            })
        );
        assert_eq!(
            location_from_freeipapi(
                FreeIpApiInfo {
                    ip_address: "203.0.113.7".to_string(),
                    country_name: "Example Country".to_string(),
                    region_name: "Example Region".to_string(),
                    city_name: "Example City".to_string(),
                },
                "203.0.113.7",
            ),
            Some(Location {
                country: "Example Country".to_string(),
                region: "Example Region".to_string(),
                city: "Example City".to_string(),
            })
        );
        assert_eq!(
            location_from_dbip(
                DbIpInfo {
                    ip_address: "203.0.113.7".to_string(),
                    country_name: "Example Country".to_string(),
                    state_prov: "Example Region".to_string(),
                    city: "Example City".to_string(),
                },
                "203.0.113.7",
            ),
            Some(Location {
                country: "Example Country".to_string(),
                region: "Example Region".to_string(),
                city: "Example City".to_string(),
            })
        );
        assert_eq!(
            location_from_ipinfo(
                IpInfoIoInfo {
                    ip: "203.0.113.7".to_string(),
                    country: "EX".to_string(),
                    region: "Example Region".to_string(),
                    city: "Example City".to_string(),
                },
                "203.0.113.7",
            ),
            Some(Location {
                country: "EX".to_string(),
                region: "Example Region".to_string(),
                city: "Example City".to_string(),
            })
        );
        assert_eq!(
            location_from_geojs(
                GeoJsInfo {
                    ip: "198.51.100.1".to_string(),
                    country: "Example Country".to_string(),
                    region: "Example Region".to_string(),
                    city: "Example City".to_string(),
                },
                "203.0.113.7",
            ),
            None
        );
    }

    #[test]
    fn geolocation_fallback_uses_next_provider_after_failure() {
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut attempted = Vec::new();
        let (location, diagnostics) = try_geolocation_providers(
            &["first.test", "second.test"],
            deadline,
            |name, _timeout| {
                attempted.push(name.to_string());
                if name == "first.test" {
                    Err("HTTP 429 Too Many Requests".to_string())
                } else {
                    Ok(Location {
                        country: "Example Country".to_string(),
                        region: "Example Region".to_string(),
                        city: "Example City".to_string(),
                    })
                }
            },
        );
        assert_eq!(attempted, vec!["first.test", "second.test"]);
        assert_eq!(diagnostics.len(), 2);
        assert_eq!(diagnostics[0].status, "失败");
        assert_eq!(diagnostics[1].status, "成功");
        assert_eq!(
            location.map(|item| item.country),
            Some("Example Country".to_string())
        );
    }

    #[test]
    fn geolocation_fallback_keeps_trying_after_partial_result_without_region() {
        let deadline = Instant::now() + Duration::from_secs(5);
        let (location, diagnostics) = try_geolocation_providers(
            &["partial.test", "complete.test"],
            deadline,
            |name, _timeout| {
                if name == "partial.test" {
                    Ok(Location {
                        country: "South Korea".to_string(),
                        region: "unknown".to_string(),
                        city: "Incheon".to_string(),
                    })
                } else {
                    Ok(Location {
                        country: "South Korea".to_string(),
                        region: "Incheon".to_string(),
                        city: "Incheon".to_string(),
                    })
                }
            },
        );
        assert_eq!(diagnostics.len(), 2);
        assert_eq!(diagnostics[0].status, "部分成功");
        assert_eq!(diagnostics[1].status, "成功");
        assert_eq!(
            location,
            Some(Location {
                country: "South Korea".to_string(),
                region: "Incheon".to_string(),
                city: "Incheon".to_string(),
            })
        );
    }

    #[test]
    fn geolocation_fallback_accepts_partial_result_when_no_provider_has_region() {
        let deadline = Instant::now() + Duration::from_secs(5);
        let (location, diagnostics) =
            try_geolocation_providers(&["only.test"], deadline, |name, _timeout| {
                assert_eq!(name, "only.test");
                Ok(Location {
                    country: "South Korea".to_string(),
                    region: "unknown".to_string(),
                    city: "Incheon".to_string(),
                })
            });
        assert_eq!(diagnostics[0].status, "部分成功");
        assert_eq!(
            location,
            Some(Location {
                country: "South Korea".to_string(),
                region: "unknown".to_string(),
                city: "Incheon".to_string(),
            })
        );
    }

    #[test]
    fn fills_region_from_metro_city_when_missing() {
        let incheon = fill_missing_region(Location {
            country: "South Korea".to_string(),
            region: "unknown".to_string(),
            city: "Incheon".to_string(),
        });
        assert_eq!(incheon.region, "Incheon");

        let seoul = fill_missing_region(Location {
            country: "South Korea".to_string(),
            region: String::new(),
            city: "seoul".to_string(),
        });
        assert_eq!(seoul.region, "seoul");

        // 非广域市的城市不能拿城市名冒充省份。
        let ordinary = fill_missing_region(Location {
            country: "South Korea".to_string(),
            region: "unknown".to_string(),
            city: "Suwon".to_string(),
        });
        assert_eq!(ordinary.region, "unknown");

        // 已有省份时保持不变。
        let complete = fill_missing_region(Location {
            country: "South Korea".to_string(),
            region: "Gyeonggi-do".to_string(),
            city: "Suwon".to_string(),
        });
        assert_eq!(complete.region, "Gyeonggi-do");
    }

    #[test]
    fn geolocation_fallback_marks_skipped_when_budget_is_exhausted() {
        let (location, diagnostics) =
            try_geolocation_providers(&["late.test"], Instant::now(), |_, _| {
                panic!("should not be called without budget")
            });
        assert_eq!(location, None);
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(diagnostics[0].status, "跳过");
    }

    #[test]
    fn ip_fallback_stops_at_first_valid_provider_after_failures() {
        let mut attempted = Vec::new();
        let (ip, diagnostics) = try_public_ip_providers(&PUBLIC_IP_PROVIDERS, |endpoint| {
            attempted.push(endpoint.to_string());
            match endpoint {
                "https://checkip.amazonaws.com" => Err("HTTP 429 Too Many Requests".to_string()),
                "https://icanhazip.com" => Err("请求超时".to_string()),
                "https://ident.me" => Ok("198.51.100.24".to_string()),
                _ => unreachable!(),
            }
        });
        assert_eq!(ip.as_deref(), Some("198.51.100.24"));
        assert_eq!(attempted.len(), 3);
        assert_eq!(diagnostics.len(), 3);
        assert_eq!(diagnostics[0].detail, "HTTP 429 Too Many Requests");
        assert_eq!(diagnostics[2].status, "成功");
    }

    #[test]
    fn ip_fallback_keeps_unknown_when_all_providers_fail() {
        let (ip, diagnostics) =
            try_public_ip_providers(&PUBLIC_IP_PROVIDERS, |_| Err("请求超时".to_string()));
        assert_eq!(ip, None);
        assert_eq!(diagnostics.len(), PUBLIC_IP_PROVIDERS.len());
        assert!(diagnostics.iter().all(|item| item.status == "失败"));
    }

    #[test]
    fn maps_ipwho_location_and_rejects_failed_lookup() {
        let location = location_from_ipwho(
            IpWhoInfo {
                success: true,
                ip: "203.0.113.7".to_string(),
                country: "Example Country".to_string(),
                region: "Example Region".to_string(),
                city: "Example City".to_string(),
            },
            "203.0.113.7",
        );
        assert_eq!(
            location,
            Some(Location {
                country: "Example Country".to_string(),
                region: "Example Region".to_string(),
                city: "Example City".to_string(),
            })
        );

        assert_eq!(
            location_from_ipwho(
                IpWhoInfo {
                    success: false,
                    ip: "203.0.113.7".to_string(),
                    country: "Example Country".to_string(),
                    region: String::new(),
                    city: String::new(),
                },
                "203.0.113.7",
            ),
            None
        );
    }

    #[test]
    fn maps_ipapi_and_rejects_mismatched_or_empty_results() {
        assert_eq!(
            location_from_ipapi(
                IpApiInfo {
                    ip: "203.0.113.7".to_string(),
                    country_name: "Example Country".to_string(),
                    region: "Example Region".to_string(),
                    city: "Example City".to_string(),
                    error: false,
                },
                "203.0.113.7",
            ),
            Some(Location {
                country: "Example Country".to_string(),
                region: "Example Region".to_string(),
                city: "Example City".to_string(),
            })
        );

        assert_eq!(
            location_from_ipapi(
                IpApiInfo {
                    ip: "198.51.100.1".to_string(),
                    country_name: "Example Country".to_string(),
                    region: String::new(),
                    city: String::new(),
                    error: false,
                },
                "203.0.113.7",
            ),
            None
        );
        assert_eq!(
            location_from_ipapi(
                IpApiInfo {
                    ip: "203.0.113.7".to_string(),
                    country_name: String::new(),
                    region: String::new(),
                    city: String::new(),
                    error: false,
                },
                "203.0.113.7",
            ),
            None
        );
    }
}
