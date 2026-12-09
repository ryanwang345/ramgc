use crate::collectors::iokit::{
    cf_dict_get_i64, cf_dict_get_string, cf_dict_get_subdict, for_each_service_properties,
};
use crate::state::GpuMetrics;

pub struct GpuCollector {
    fallback_chip: String,
}

impl GpuCollector {
    pub fn new(fallback_chip: String) -> Self {
        Self { fallback_chip }
    }

    pub fn sample(&self) -> GpuMetrics {
        let mut chip_name = self.fallback_chip.clone();
        let mut core_count: Option<u32> = None;
        let mut device_pct: f32 = 0.0;
        let mut render_pct: f32 = 0.0;
        let mut tiler_pct: f32 = 0.0;
        let mut found_stats = false;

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
            if let Some(stats) = cf_dict_get_subdict(dict, "PerformanceStatistics") {
                let d = cf_dict_get_i64(&stats, "Device Utilization %");
                let r = cf_dict_get_i64(&stats, "Renderer Utilization %");
                let t = cf_dict_get_i64(&stats, "Tiler Utilization %");
                if d.is_some() || r.is_some() || t.is_some() {
                    device_pct = d.unwrap_or(0).clamp(0, 100) as f32;
                    render_pct = r.unwrap_or(0).clamp(0, 100) as f32;
                    tiler_pct = t.unwrap_or(0).clamp(0, 100) as f32;
                    found_stats = true;
                }
            }
        });

        // On some Apple Silicon Macs gpu-core-count lives on AGXAccelerator/IOGPU node
        if core_count.is_none() {
            for_each_service_properties("AGXAccelerator", |dict| {
                if let Some(cores) = cf_dict_get_i64(dict, "gpu-core-count") {
                    if cores > 0 {
                        core_count = Some(cores as u32);
                    }
                }
            });
        }

        let _ = found_stats;
        GpuMetrics {
            chip_name,
            core_count,
            device_pct,
            render_pct,
            tiler_pct,
        }
    }
}
