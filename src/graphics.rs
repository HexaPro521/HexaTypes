//! Desktop: draws with Vulkan, DirectX 12 or Metal, or with OpenGL where these don't work.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use eframe::egui_wgpu::{WgpuSetup, WgpuSetupCreateNew};
use eframe::{NativeOptions, Renderer};
use wgpu::{Backend, Backends, DeviceType};

use crate::session::Graphics;

/// wgpu 30 can't use DirectX 12 in 32-bit programs: it aligns the parts of a pipeline to 8 bytes
/// instead of the size of a pointer (`RenderPipelineStateStream::add_object`).
const DIRECTX: bool = cfg!(all(windows, target_pointer_width = "64"));

/// One way to draw. Earlier ones in the list are tried first.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Way {
    /// `true` accepts drivers that draw with the processor.
    Gpu(Backend, bool),
    OpenGl,
}

fn ways(choice: Graphics) -> Vec<Way> {
    let first = match choice {
        Graphics::Vulkan => Some(Way::Gpu(Backend::Vulkan, true)),
        Graphics::DirectX if DIRECTX => Some(Way::Gpu(Backend::Dx12, true)),
        Graphics::OpenGl => Some(Way::OpenGl),
        Graphics::Automatic | Graphics::DirectX => None,
    };
    let usual: &[Way] = if DIRECTX {
        // Virtual machines often have no OpenGL at all, but Windows can always emulate DirectX.
        &[Way::Gpu(Backend::Dx12, false), Way::Gpu(Backend::Vulkan, false), Way::OpenGl, Way::Gpu(Backend::Dx12, true)]
    } else if cfg!(target_os = "macos") {
        &[Way::Gpu(Backend::Metal, false), Way::OpenGl]
    } else {
        &[Way::Gpu(Backend::Vulkan, false), Way::OpenGl]
    };
    let mut all: Vec<_> = first.into_iter().collect();
    all.extend(usual.iter().filter(|w| Some(**w) != first));
    all
}

/// The choices that exist on this system.
pub fn choices() -> &'static [Graphics] {
    if DIRECTX {
        &[Graphics::Automatic, Graphics::DirectX, Graphics::Vulkan, Graphics::OpenGl]
    } else if cfg!(not(target_os = "macos")) {
        &[Graphics::Automatic, Graphics::Vulkan, Graphics::OpenGl]
    } else {
        &[Graphics::Automatic, Graphics::OpenGl]
    }
}

fn prepare(options: &mut NativeOptions, way: Way) {
    let Way::Gpu(backend, emulated) = way else {
        options.renderer = Renderer::Glow;
        return;
    };
    options.renderer = Renderer::Wgpu;
    let mut setup = WgpuSetupCreateNew::without_display_handle();
    // Loading only one driver makes the start faster.
    setup.instance_descriptor.backends = Backends::from(backend);
    // The first adapter usually drives the screen. The fastest one may be a second chip
    // that laptops keep switched off, and would have to copy every picture over.
    setup.native_adapter_selector = Some(Arc::new(move |all, surface| {
        let real = |a: &&wgpu::Adapter| a.get_info().device_type != DeviceType::Cpu;
        let mut usable = all.iter().filter(|a| surface.is_none_or(|s| a.is_surface_supported(s)));
        usable.clone().find(real).or_else(|| usable.next().filter(|_| emulated)).cloned()
            .ok_or_else(|| format!("no adapter for {backend:?}"))
    }));
    // A page of text needs little; the default reserves memory as games want it.
    let usual = setup.device_descriptor.clone();
    setup.device_descriptor =
        Arc::new(move |a| wgpu::DeviceDescriptor { memory_hints: wgpu::MemoryHints::MemoryUsage, ..usual(a) });
    options.wgpu_options.wgpu_setup = WgpuSetup::CreateNew(setup);
}

/// Name of what is in use, for the settings.
pub fn describe(cc: &eframe::CreationContext) -> String {
    match &cc.wgpu_render_state {
        Some(s) => {
            let i = s.adapter.get_info();
            let api = match i.backend {
                Backend::Dx12 => "DirectX 12",
                Backend::Vulkan => "Vulkan",
                Backend::Metal => "Metal",
                _ => "OpenGL",
            };
            format!("{api}, {}", i.name)
        }
        None => "OpenGL".into(),
    }
}

/// Exists from the start until pictures appear. A driver that crashes leaves it behind.
pub struct Marker(PathBuf);

impl Marker {
    pub fn new(dir: &Path) -> Self {
        Self(dir.join("starting"))
    }
    pub fn found(&self) -> bool {
        self.0.exists()
    }
    pub fn set(&self) {
        let _ = std::fs::write(&self.0, "");
    }
    pub fn clear(&self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Calls `run` with one way to draw after the other until one starts the app, which
/// `run` reports through the cell. Fails with the reasons of all of them.
pub fn start(
    choice: Graphics, options: impl Fn() -> NativeOptions, mut run: impl FnMut(NativeOptions, &Cell<bool>) -> eframe::Result,
) -> Result<(), String> {
    let started = Cell::new(false);
    let mut errors: Vec<String> = vec![];
    for way in ways(choice) {
        let mut o = options();
        prepare(&mut o, way);
        let Err(e) = run(o, &started) else { return Ok(()) };
        if started.get() {
            return Err(e.to_string());
        }
        let e = e.to_string();
        if !errors.contains(&e) {
            errors.push(e);
        }
    }
    Err(errors.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn falls_back() {
        for c in choices() {
            let w = ways(*c);
            assert!(w.contains(&Way::OpenGl) && w.len() > 1);
            assert_eq!(w.iter().filter(|x| **x == w[0]).count(), 1);
        }
        assert_eq!(ways(Graphics::OpenGl)[0], Way::OpenGl);
        // The setting may come from another version of the program.
        let directx = ways(Graphics::DirectX).iter().any(|w| matches!(w, Way::Gpu(Backend::Dx12, _)));
        assert_eq!(directx, DIRECTX);
        let mut tries = 0;
        let options = NativeOptions::default;
        let r = start(Graphics::Automatic, options, |_, started| {
            tries += 1;
            started.set(tries == 2);
            if tries == 2 { Ok(()) } else { Err(eframe::Error::AppCreation("no driver".into())) }
        });
        assert!(r.is_ok() && tries == 2);
        // An error of the running app is no reason to start it again.
        let mut tries = 0;
        let r = start(Graphics::Automatic, options, |_, started| {
            tries += 1;
            started.set(true);
            Err(eframe::Error::AppCreation("later".into()))
        });
        assert!(r.is_err() && tries == 1);
        // The first reason counts too: later tries often fail only because of it.
        let mut tries = 0;
        let r = start(Graphics::Automatic, options, |_, _| {
            tries += 1;
            Err(eframe::Error::AppCreation(if tries == 1 { "cause" } else { "effect" }.into()))
        });
        let e = r.unwrap_err();
        assert!(e.contains("cause") && e.matches("effect").count() == 1, "{e}");
    }
}
