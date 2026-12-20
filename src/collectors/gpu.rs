use crate::collectors::iokit::{
    cf_dict_get_i64, cf_dict_get_string, cf_dict_get_subdict, cf_dict_get_u32_array,
    for_each_service_properties, for_each_service_property_dict,
};
use crate::collectors::smc::SmcConnection;
use crate::state::GpuMetrics;

pub struct GpuCollector {
    chip_name: String,
    core_count: Option<u32>,
    die_core_slots: Option<u32>,
    mgpu_count: Option<u32>,
    gp_count: Option<u32>,
    gpu_gen: Option<u32>,
    metal_plugin: Option<String>,
    core_masks: Vec<u32>,
}

impl GpuCollector {
    /// Discover static GPU hardware topology once at startup so per-tick polling
    /// fetches only the lightweight `PerformanceStatistics` sub-dictionary.
    pub fn new(fallback_chip: String) -> Self {
        let mut chip_name = fallback_chip;
        let mut core_count: Option<u32> = None;
        let mut die_core_slots: Option<u32> = None;
        let mut mgpu_count: Option<u32> = None;
        let mut gp_count: Option<u32> = None;
        let mut gpu_gen: Option<u32> = None;
        let mut metal_plugin: Option<String> = None;
        let mut core_masks: Vec<u32> = Vec::new();

        for_each_service_properties("IOAccelerator", |dict| {
            if let Some(model) = cf_dict_get_string(dict, "model") {
                if !model.is_empty() {
                    chip_name = model;
                }
            }
            if let Some(cores) = cf_dict_get_i64(dict, "gpu-core-count") {
                if cores > 0 {
                    core_count = Some(cores as u32);
                }
            }
            if metal_plugin.is_none() {
                metal_plugin = cf_dict_get_string(dict, "MetalPluginName")
                    .or_else(|| cf_dict_get_string(dict, "IOClass"));
            }
            if let Some(cfg) = cf_dict_get_subdict(dict, "GPUConfigurationVariable") {
                if let Some(v) = cf_dict_get_i64(&cfg, "num_cores").filter(|&v| v > 0) {
                    die_core_slots = Some(v as u32);
                }
                if let Some(v) = cf_dict_get_i64(&cfg, "num_mgpus").filter(|&v| v > 0) {
                    mgpu_count = Some(v as u32);
                }
                if let Some(v) = cf_dict_get_i64(&cfg, "num_gps").filter(|&v| v > 0) {
                    gp_count = Some(v as u32);
                }
                if let Some(v) = cf_dict_get_i64(&cfg, "gpu_gen").filter(|&v| v > 0) {
                    gpu_gen = Some(v as u32);
                }
                let masks = cf_dict_get_u32_array(&cfg, "core_mask_list");
                if !masks.is_empty() {
                    core_masks = masks;
                }
            }
        });

        Self {
            chip_name,
            core_count,
            die_core_slots,
            mgpu_count,
            gp_count,
            gpu_gen,
            metal_plugin,
            core_masks,
        }
    }

    pub fn sample(
        &self,
        smc: Option<&SmcConnection>,
        iohid_gpu_temp: Option<f32>,
        power_watts: Option<f32>,
    ) -> GpuMetrics {
        let mut device_pct: f32 = 0.0;
        let mut render_pct: f32 = 0.0;
        let mut tiler_pct: f32 = 0.0;

        let mut in_use_mem_bytes: u64 = 0;
        let mut alloc_mem_bytes: u64 = 0;
        let mut pb_size_bytes: u64 = 0;
        let mut tiled_scene_bytes: u64 = 0;
        let mut split_scene_count: u64 = 0;
        let mut recovery_count: u64 = 0;
        let mut last_submit_pid: Option<i32> = None;

        for_each_service_property_dict("IOAccelerator", "PerformanceStatistics", |stats| {
            let d = cf_dict_get_i64(stats, "Device Utilization %");
            let r = cf_dict_get_i64(stats, "Renderer Utilization %");
            let t = cf_dict_get_i64(stats, "Tiler Utilization %");
            if d.is_some() || r.is_some() || t.is_some() {
                device_pct = d.unwrap_or(0).clamp(0, 100) as f32;
                render_pct = r.unwrap_or(0).clamp(0, 100) as f32;
                tiler_pct = t.unwrap_or(0).clamp(0, 100) as f32;
            }
            if let Some(v) = cf_dict_get_i64(stats, "In use system memory").filter(|&v| v >= 0) {
                in_use_mem_bytes = v as u64;
            }
            if let Some(v) = cf_dict_get_i64(stats, "Alloc system memory").filter(|&v| v >= 0) {
                alloc_mem_bytes = v as u64;
            }
            if let Some(v) = cf_dict_get_i64(stats, "Allocated PB Size").filter(|&v| v >= 0) {
                pb_size_bytes = v as u64;
            }
            if let Some(v) = cf_dict_get_i64(stats, "TiledSceneBytes").filter(|&v| v >= 0) {
                tiled_scene_bytes = v as u64;
            }
            if let Some(v) = cf_dict_get_i64(stats, "SplitSceneCount").filter(|&v| v >= 0) {
                split_scene_count = v as u64;
            }
            if let Some(v) = cf_dict_get_i64(stats, "recoveryCount").filter(|&v| v >= 0) {
                recovery_count = v as u64;
            }
        });

        for_each_service_property_dict("IOAccelerator", "AGCInfo", |agc| {
            if let Some(pid) = cf_dict_get_i64(agc, "fLastSubmissionPID").filter(|&p| p > 0) {
                last_submit_pid = Some(pid as i32);
            }
        });

        let temp_c = read_smc_gpu_temp(smc).or(iohid_gpu_temp);

        GpuMetrics {
            chip_name: self.chip_name.clone(),
            core_count: self.core_count,
            die_core_slots: self.die_core_slots,
            mgpu_count: self.mgpu_count,
            gp_count: self.gp_count,
            gpu_gen: self.gpu_gen,
            metal_plugin: self.metal_plugin.clone(),
            core_masks: self.core_masks.clone(),
            device_pct,
            render_pct,
            tiler_pct,
            temp_c,
            power_watts,
            in_use_mem_bytes,
            alloc_mem_bytes,
            pb_size_bytes,
            tiled_scene_bytes,
            split_scene_count,
            recovery_count,
            last_submit_pid,
        }
    }
}

fn read_smc_gpu_temp(smc: Option<&SmcConnection>) -> Option<f32> {
    let smc = smc?;
    const KEYS: &[&str] = &["Tg05", "Tg0D", "Tg0L", "Tg0T", "Tg0f", "Tg0j", "TG0P", "TG0D"];
    let mut s = 0.0f32;
    let mut c = 0usize;
    for &k in KEYS {
        if let Some(t) = smc.read_key_f32(k) {
            if (10.0..=115.0).contains(&t) {
                s += t;
                c += 1;
            }
        }
    }
    if c > 0 {
        Some(s / c as f32)
    } else {
        None
    }
}
