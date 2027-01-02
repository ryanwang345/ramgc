//! Single-source telemetry hub & subscriber over a local Unix Domain Socket.
//!
//! When `vitals --stream` runs (e.g. owned by `VitalsMenu.app`), it exposes the exact
//! same NDJSON frames on `/tmp/vitals-<uid>.sock` (`0600`). Any `vitals` / `sudo vitals`
//! TUI instance attaches to that socket so both UIs display **identical** readings with
//! **zero duplicate hardware sampling**. If no hub is running, clients fall back silently
//! to their own local `SystemCollector`.

use crate::state::{
    BatteryMetrics, FanInfo, MemoryPressure, NetInterfaceInfo, SystemSnapshot, ThermalState,
    VolumeInfo,
};
use serde_json::Value;
use std::io::{self, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// Resolve the shared socket path using `SUDO_UID` (when invoked via `sudo vitals`)
/// so root TUI attaches straight to the user's `VitalsMenu` hub.
pub fn socket_path() -> PathBuf {
    let uid = std::env::var("SUDO_UID")
        .ok()
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or_else(|| unsafe { libc::getuid() });
    PathBuf::from(format!("/tmp/vitals-{}.sock", uid))
}

pub fn snapshot_cache_path() -> PathBuf {
    let uid = std::env::var("SUDO_UID")
        .ok()
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or_else(|| unsafe { libc::getuid() });
    PathBuf::from(format!("/tmp/vitals-{}.json", uid))
}

/// Read the latest cached snapshot (< 1 ms, zero sleep) if a hub wrote it within the last 5 seconds.
pub fn read_cached_snapshot() -> Option<String> {
    let path = snapshot_cache_path();
    let meta = std::fs::metadata(&path).ok()?;
    let age = meta.modified().ok()?.elapsed().ok()?;
    if age > Duration::from_secs(5) {
        return None;
    }
    std::fs::read_to_string(&path).ok().filter(|s| !s.is_empty())
}

/// Non-blocking broadcast hub embedded inside `vitals --stream`.
pub struct SharedHub {
    path: PathBuf,
    cache_path: PathBuf,
    listener: Option<UnixListener>,
    clients: Vec<UnixStream>,
    /// Keep the last emitted frame so newly connected clients sync instantly.
    last_frame: Vec<u8>,
}

impl SharedHub {
    pub fn bind_default() -> Self {
        let path = socket_path();
        let cache_path = snapshot_cache_path();
        // Best-effort cleanup of stale socket file (ignore if in use or absent)
        if path.exists() {
            if UnixStream::connect(&path).is_err() {
                let _ = std::fs::remove_file(&path);
            } else {
                // Another hub already owns the socket — stay passive on the socket side
                return Self {
                    path,
                    cache_path,
                    listener: None,
                    clients: Vec::new(),
                    last_frame: Vec::new(),
                };
            }
        }
        let listener = UnixListener::bind(&path).ok().and_then(|l| {
            let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
            l.set_nonblocking(true).ok()?;
            Some(l)
        });
        Self {
            path,
            cache_path,
            listener,
            clients: Vec::new(),
            last_frame: Vec::new(),
        }
    }

    /// Accept any newly arrived subscriber immediately and push `last_frame` without waiting for the next tick.
    pub fn accept_pending(&mut self) {
        let Some(ref listener) = self.listener else {
            return;
        };
        while let Ok((mut stream, _)) = listener.accept() {
            let _ = stream.set_nonblocking(true);
            if !self.last_frame.is_empty() {
                let _ = stream.write_all(&self.last_frame);
            }
            self.clients.push(stream);
        }
    }

    pub fn broadcast(&mut self, frame: &[u8]) {
        self.accept_pending();
        if self.listener.is_some() {
            // Atomically refresh tiny cache file so `vitals` TUI displays real metrics in < 1 ms on launch
            let tmp = self.cache_path.with_extension("json.tmp");
            if std::fs::write(&tmp, frame).is_ok() {
                let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
                let _ = std::fs::rename(&tmp, &self.cache_path);
            }
        }
        if !self.clients.is_empty() {
            self.clients.retain_mut(|client| match client.write_all(frame) {
                Ok(()) => true,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => true,
                Err(_) => false,
            });
        }
        self.last_frame.clear();
        self.last_frame.extend_from_slice(frame);
    }
}

impl Drop for SharedHub {
    fn drop(&mut self) {
        if self.listener.is_some() {
            let _ = std::fs::remove_file(&self.path);
            let _ = std::fs::remove_file(&self.cache_path);
        }
    }
}

/// Non-blocking subscriber used by `TuiApp` to mirror the shared hub 1:1.
pub struct SharedClient {
    path: PathBuf,
    stream: Option<UnixStream>,
    buf: Vec<u8>,
    last_attempt: Option<Instant>,
    last_frame_at: Option<Instant>,
}

impl SharedClient {
    pub fn new() -> Self {
        let mut c = Self {
            path: socket_path(),
            stream: None,
            buf: Vec::with_capacity(16 * 1024),
            last_attempt: None,
            last_frame_at: None,
        };
        c.try_connect();
        c
    }

    fn try_connect(&mut self) {
        self.last_attempt = Some(Instant::now());
        if let Ok(s) = UnixStream::connect(&self.path) {
            let _ = s.set_nonblocking(true);
            self.stream = Some(s);
            self.buf.clear();
        }
    }

    /// True if a live frame arrived recently from the shared hub.
    pub fn is_synced(&self) -> bool {
        self.last_frame_at
            .map(|t| t.elapsed() < Duration::from_secs(6))
            .unwrap_or(false)
    }

    /// Drain socket non-blockingly and return the newest complete NDJSON line, if any.
    pub fn poll_latest(&mut self) -> Option<String> {
        if self.stream.is_none() {
            let due = self
                .last_attempt
                .map(|t| t.elapsed() >= Duration::from_secs(2))
                .unwrap_or(true);
            if due {
                self.try_connect();
            }
        }
        let Some(stream) = self.stream.as_mut() else {
            return None;
        };
        let mut tmp = [0u8; 8192];
        let mut disconnected = false;
        loop {
            match stream.read(&mut tmp) {
                Ok(0) => {
                    disconnected = true;
                    break;
                }
                Ok(n) => {
                    self.buf.extend_from_slice(&tmp[..n]);
                    if self.buf.len() > 2 * 1024 * 1024 {
                        self.buf.clear();
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(_) => {
                    disconnected = true;
                    break;
                }
            }
        }
        if disconnected {
            self.stream = None;
            self.buf.clear();
            return None;
        }
        let mut latest: Option<Vec<u8>> = None;
        while let Some(pos) = self.buf.iter().position(|&b| b == b'\n') {
            if pos > 0 {
                latest = Some(self.buf[..pos].to_vec());
            }
            self.buf.drain(..=pos);
        }
        if let Some(bytes) = latest {
            self.last_frame_at = Some(Instant::now());
            String::from_utf8(bytes).ok()
        } else {
            None
        }
    }
}

/// Overlay hardware metrics from a shared hub JSON frame onto `snap` so TUI displays
/// the exact same numbers as `VitalsMenu.app`.
pub fn apply_shared_json(line: &str, snap: &mut SystemSnapshot) -> bool {
    let Ok(v) = serde_json::from_str::<Value>(line) else {
        return false;
    };
    let Some(obj) = v.as_object() else {
        return false;
    };

    if let Some(cpu) = obj.get("cpu").and_then(Value::as_object) {
        if let Some(x) = f32_field(cpu, "user_pct") {
            snap.cpu.user_pct = x;
        }
        if let Some(x) = f32_field(cpu, "system_pct") {
            snap.cpu.system_pct = x;
        }
        if let Some(x) = f32_field(cpu, "idle_pct") {
            snap.cpu.idle_pct = x;
        }
        snap.cpu.temp_c = f32_field(cpu, "temp_c");
        snap.cpu.power_watts = f32_field(cpu, "power_watts");
        if let Some(ts) = cpu.get("thermal_state").and_then(Value::as_str) {
            snap.cpu.thermal_state = match ts {
                "Fair" => ThermalState::Fair,
                "Serious" => ThermalState::Serious,
                "Critical" => ThermalState::Critical,
                _ => ThermalState::Nominal,
            };
        }
        if let Some(arr) = cpu.get("per_core_pct").and_then(Value::as_array) {
            snap.cpu.per_core_pct = arr.iter().filter_map(|n| n.as_f64().map(|f| f as f32)).collect();
        }
        if let Some(arr) = cpu.get("load_avg").and_then(Value::as_array) {
            if arr.len() == 3 {
                snap.cpu.load_avg = [
                    arr[0].as_f64().unwrap_or(0.0),
                    arr[1].as_f64().unwrap_or(0.0),
                    arr[2].as_f64().unwrap_or(0.0),
                ];
            }
        }
        if let Some(u) = cpu.get("uptime_secs").and_then(Value::as_u64) {
            snap.cpu.uptime_secs = u;
        }
    }

    if let Some(gpu) = obj.get("gpu").and_then(Value::as_object) {
        if let Some(x) = f32_field(gpu, "device_pct") {
            snap.gpu.device_pct = x;
        }
        if let Some(x) = f32_field(gpu, "render_pct") {
            snap.gpu.render_pct = x;
        }
        if let Some(x) = f32_field(gpu, "tiler_pct") {
            snap.gpu.tiler_pct = x;
        }
        snap.gpu.temp_c = f32_field(gpu, "temp_c");
        snap.gpu.power_watts = f32_field(gpu, "power_watts");
        if let Some(x) = gpu.get("in_use_mem_bytes").and_then(Value::as_u64) {
            snap.gpu.in_use_mem_bytes = x;
        }
        if let Some(x) = gpu.get("alloc_mem_bytes").and_then(Value::as_u64) {
            snap.gpu.alloc_mem_bytes = x;
        }
        if let Some(x) = gpu.get("pb_size_bytes").and_then(Value::as_u64) {
            snap.gpu.pb_size_bytes = x;
        }
        if let Some(x) = gpu.get("tiled_scene_bytes").and_then(Value::as_u64) {
            snap.gpu.tiled_scene_bytes = x;
        }
        if let Some(x) = gpu.get("split_scene_count").and_then(Value::as_u64) {
            snap.gpu.split_scene_count = x;
        }
        if let Some(x) = gpu.get("recovery_count").and_then(Value::as_u64) {
            snap.gpu.recovery_count = x;
        }
        snap.gpu.last_submit_pid = gpu.get("last_submit_pid").and_then(Value::as_i64).map(|x| x as i32);
    }

    if let Some(ram) = obj.get("ram").and_then(Value::as_object) {
        if let Some(x) = ram.get("used_bytes").and_then(Value::as_u64) {
            snap.ram.used_bytes = x;
        }
        if let Some(x) = ram.get("total_bytes").and_then(Value::as_u64) {
            snap.ram.total_bytes = x;
        }
        if let Some(x) = ram.get("app_bytes").and_then(Value::as_u64) {
            snap.ram.app_bytes = x;
        }
        if let Some(x) = ram.get("wired_bytes").and_then(Value::as_u64) {
            snap.ram.wired_bytes = x;
        }
        if let Some(x) = ram.get("compressed_bytes").and_then(Value::as_u64) {
            snap.ram.compressed_bytes = x;
        }
        if let Some(x) = ram.get("swap_used_bytes").and_then(Value::as_u64) {
            snap.ram.swap_used_bytes = x;
        }
        if let Some(x) = ram.get("swap_total_bytes").and_then(Value::as_u64) {
            snap.ram.swap_total_bytes = x;
        }
        if let Some(x) = ram.get("pageins_per_sec").and_then(Value::as_f64) {
            snap.ram.pageins_per_sec = x;
        }
        if let Some(x) = ram.get("pageouts_per_sec").and_then(Value::as_f64) {
            snap.ram.pageouts_per_sec = x;
        }
        if let Some(x) = ram.get("decompressions_per_sec").and_then(Value::as_f64) {
            snap.ram.decompressions_per_sec = x;
        }
        if let Some(p) = ram.get("pressure").and_then(Value::as_str) {
            snap.ram.pressure = match p {
                "Warn" => MemoryPressure::Warn,
                "Critical" => MemoryPressure::Critical,
                _ => MemoryPressure::Normal,
            };
        }
    }

    if let Some(disk) = obj.get("disk").and_then(Value::as_object) {
        if let Some(x) = disk.get("used_bytes").and_then(Value::as_u64) {
            snap.disk.used_bytes = x;
        }
        if let Some(x) = disk.get("total_bytes").and_then(Value::as_u64) {
            snap.disk.total_bytes = x;
        }
        if let Some(x) = disk.get("read_bytes_per_sec").and_then(Value::as_f64) {
            snap.disk.read_bytes_per_sec = x;
        }
        if let Some(x) = disk.get("write_bytes_per_sec").and_then(Value::as_f64) {
            snap.disk.write_bytes_per_sec = x;
        }
        if let Some(x) = disk.get("internal_read_bytes_per_sec").and_then(Value::as_f64) {
            snap.disk.internal_read_bytes_per_sec = x;
        }
        if let Some(x) = disk.get("internal_write_bytes_per_sec").and_then(Value::as_f64) {
            snap.disk.internal_write_bytes_per_sec = x;
        }
        if let Some(x) = disk.get("external_read_bytes_per_sec").and_then(Value::as_f64) {
            snap.disk.external_read_bytes_per_sec = x;
        }
        if let Some(x) = disk.get("external_write_bytes_per_sec").and_then(Value::as_f64) {
            snap.disk.external_write_bytes_per_sec = x;
        }
        snap.disk.ssd_temp_c = f32_field(disk, "ssd_temp_c");
        snap.disk.external_ssd_temp_c = f32_field(disk, "external_ssd_temp_c");
        snap.disk.external_ssd_health_pct = disk.get("external_ssd_health_pct").and_then(Value::as_u64).map(|x| x as u8);
        snap.disk.ssd_power_watts = f32_field(disk, "ssd_power_watts");
        snap.disk.ssd_health_pct = disk.get("ssd_health_pct").and_then(Value::as_u64).map(|x| x as u8);
        snap.disk.ssd_tbw_tb = disk.get("ssd_tbw_tb").and_then(Value::as_f64);
        if let Some(arr) = disk.get("volumes").and_then(Value::as_array) {
            snap.disk.volumes = arr
                .iter()
                .filter_map(|item| {
                    let o = item.as_object()?;
                    Some(VolumeInfo {
                        name: o.get("name")?.as_str()?.to_string(),
                        mount_point: o.get("mount_point")?.as_str()?.to_string(),
                        fs_type: o.get("fs_type")?.as_str()?.to_string(),
                        used_bytes: o.get("used_bytes")?.as_u64()?,
                        total_bytes: o.get("total_bytes")?.as_u64()?,
                        is_internal: o.get("is_internal")?.as_bool()?,
                    })
                })
                .collect();
        }
    }

    if let Some(bat) = obj.get("battery").and_then(Value::as_object) {
        snap.battery = Some(BatteryMetrics {
            charge_pct: f32_field(bat, "charge_pct").unwrap_or(0.0),
            is_charging: bat.get("is_charging").and_then(Value::as_bool).unwrap_or(false),
            external_connected: bat.get("external_connected").and_then(Value::as_bool).unwrap_or(false),
            fully_charged: bat.get("fully_charged").and_then(Value::as_bool).unwrap_or(false),
            power_watts: f32_field(bat, "power_watts"),
            adapter_watts: f32_field(bat, "adapter_watts"),
            health_pct: f32_field(bat, "health_pct"),
            cycle_count: bat.get("cycle_count").and_then(Value::as_u64).map(|x| x as u32),
            temp_c: f32_field(bat, "temp_c"),
            time_remaining_mins: bat.get("time_remaining_mins").and_then(Value::as_u64).map(|x| x as u32),
        });
    } else if obj.get("battery").is_some() {
        snap.battery = None;
    }

    snap.system_power_watts = obj.get("system_power_watts").and_then(Value::as_f64).map(|x| x as f32);

    if let Some(fan) = obj.get("fan").and_then(Value::as_object) {
        if let Some(arr) = fan.get("fans").and_then(Value::as_array) {
            snap.fan.fans = arr
                .iter()
                .filter_map(|item| {
                    let o = item.as_object()?;
                    Some(FanInfo {
                        index: o.get("index")?.as_u64()? as usize,
                        rpm: f32_field(o, "rpm")?,
                        min_rpm: f32_field(o, "min_rpm"),
                        max_rpm: f32_field(o, "max_rpm"),
                        target_rpm: f32_field(o, "target_rpm"),
                        duty_pct: f32_field(o, "duty_pct"),
                        power_watts: f32_field(o, "power_watts"),
                        power_is_estimated: o.get("power_is_estimated").and_then(Value::as_bool).unwrap_or(true),
                        manual_mode: o.get("manual_mode").and_then(Value::as_bool).unwrap_or(false),
                    })
                })
                .collect();
        }
    }

    if let Some(net) = obj.get("net").and_then(Value::as_object) {
        if let Some(x) = net.get("down_bytes_per_sec").and_then(Value::as_f64) {
            snap.net.down_bytes_per_sec = x;
        }
        if let Some(x) = net.get("up_bytes_per_sec").and_then(Value::as_f64) {
            snap.net.up_bytes_per_sec = x;
        }
        if let Some(s) = net.get("local_ip").and_then(Value::as_str) {
            snap.net.local_ip = s.to_string();
        }
        if let Some(s) = net.get("primary_iface").and_then(Value::as_str) {
            snap.net.primary_iface = s.to_string();
        }
        if let Some(arr) = net.get("interfaces").and_then(Value::as_array) {
            snap.net.interfaces = arr
                .iter()
                .filter_map(|item| {
                    let o = item.as_object()?;
                    Some(NetInterfaceInfo {
                        name: o.get("name")?.as_str()?.to_string(),
                        ipv4: o.get("ipv4").and_then(Value::as_str).map(String::from),
                        rx_bytes: o.get("rx_bytes")?.as_u64()?,
                        tx_bytes: o.get("tx_bytes")?.as_u64()?,
                        is_up: o.get("is_up")?.as_bool()?,
                    })
                })
                .collect();
        }
    }

    true
}

fn f32_field(map: &serde_json::Map<String, Value>, key: &str) -> Option<f32> {
    map.get(key).and_then(Value::as_f64).map(|x| x as f32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_hub_and_client_roundtrip_snapshot() {
        let path = PathBuf::from(format!("/tmp/vitals-test-{}.sock", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let listener = UnixListener::bind(&path).unwrap();
        listener.set_nonblocking(true).unwrap();
        let mut client = SharedClient {
            path: path.clone(),
            stream: None,
            buf: Vec::new(),
            last_attempt: None,
            last_frame_at: None,
        };
        assert!(client.poll_latest().is_none());
        let (mut srv, _) = listener.accept().unwrap();
        srv.write_all(b"{\"cpu\":{\"user_pct\":12.5,\"system_pct\":3.5,\"idle_pct\":84.0,\"temp_c\":51.2,\"power_watts\":4.5}}\n")
            .unwrap();
        let line = client.poll_latest().expect("should receive frame");
        assert!(line.contains("51.2"));
        assert!(client.is_synced());
        let _ = std::fs::remove_file(&path);
    }
}
