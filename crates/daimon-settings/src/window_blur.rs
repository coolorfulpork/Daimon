// SPDX-License-Identifier: Apache-2.0
//! Real desktop HostBackdrop Gaussian blur composed below the DirectComposition
//! UI swap chain and clipped to the panel and detached navigation rail.
//! Faithful pure-Rust port of PanelUI's `windowblur.cpp`.

use crate::panel_math::{PanelProjection, RoundedBounds, WindowShape, DEFAULT_BLUR_RADIUS};
use std::cell::Cell;
use std::ffi::c_void;
use std::mem::size_of;
use std::sync::Mutex;
use windows::core::{implement, Interface, Result as WinResult, GUID, HSTRING, PCWSTR};
use windows::Foundation::Collections::{IIterable, IIterable_Impl, IIterator, IIterator_Impl};
use windows::Foundation::Numerics::{Matrix4x4, Vector2, Vector3};
use windows::Foundation::{IPropertyValue, PropertyValue};
use windows::Graphics::Effects::{
    IGraphicsEffect, IGraphicsEffectSource, IGraphicsEffectSource_Impl, IGraphicsEffect_Impl,
};
use windows::System::{DispatcherQueue, DispatcherQueueController};
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::{
    CompositionEffectBrush, CompositionEffectSourceParameter,
    CompositionRoundedRectangleGeometry, Compositor, ContainerVisual, SpriteVisual,
};
use windows::Win32::Foundation::{E_INVALIDARG, HWND, RPC_E_CHANGED_MODE};
use windows::Win32::Graphics::Direct2D::{
    CLSID_D2D1GaussianBlur, D2D1_GAUSSIANBLUR_OPTIMIZATION_BALANCED,
    D2D1_GAUSSIANBLUR_PROP_BORDER_MODE, D2D1_GAUSSIANBLUR_PROP_OPTIMIZATION,
    D2D1_GAUSSIANBLUR_PROP_STANDARD_DEVIATION,
};
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_USE_HOSTBACKDROPBRUSH};
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::System::WinRT::Graphics::Direct2D::{
    IGraphicsEffectD2D1Interop, IGraphicsEffectD2D1Interop_Impl,
    GRAPHICS_EFFECT_PROPERTY_MAPPING, GRAPHICS_EFFECT_PROPERTY_MAPPING_DIRECT,
};
use windows::Win32::System::WinRT::{
    CreateDispatcherQueueController, DispatcherQueueOptions, RoInitialize, DQTAT_COM_STA,
    DQTYPE_THREAD_CURRENT, RO_INIT_SINGLETHREADED,
};

const D2D1_BORDER_MODE_HARD_VAL: u32 = 1;

#[implement(IGraphicsEffect, IGraphicsEffectSource, IGraphicsEffectD2D1Interop)]
struct GaussianBlurEffect {
    name: Mutex<HSTRING>,
    source: IGraphicsEffectSource,
}

impl GaussianBlurEffect {
    fn new(source: IGraphicsEffectSource) -> Self {
        Self {
            name: Mutex::new(HSTRING::from("Gaussian")),
            source,
        }
    }
}

impl IGraphicsEffectSource_Impl for GaussianBlurEffect_Impl {}

impl IGraphicsEffect_Impl for GaussianBlurEffect_Impl {
    fn Name(&self) -> WinResult<HSTRING> {
        Ok(self
            .name
            .lock()
            .map(|g| g.clone())
            .unwrap_or_else(|_| HSTRING::from("Gaussian")))
    }

    fn SetName(&self, name: &HSTRING) -> WinResult<()> {
        if let Ok(mut g) = self.name.lock() {
            *g = name.clone();
        }
        Ok(())
    }
}

impl IGraphicsEffectD2D1Interop_Impl for GaussianBlurEffect_Impl {
    fn GetEffectId(&self) -> WinResult<GUID> {
        Ok(CLSID_D2D1GaussianBlur)
    }

    fn GetNamedPropertyMapping(
        &self,
        name: &PCWSTR,
        index: *mut u32,
        mapping: *mut GRAPHICS_EFFECT_PROPERTY_MAPPING,
    ) -> WinResult<()> {
        let s = unsafe { name.to_string().unwrap_or_default() };
        if !s.eq_ignore_ascii_case("Radius") {
            return Err(windows::core::Error::from_hresult(E_INVALIDARG));
        }
        unsafe {
            *index = D2D1_GAUSSIANBLUR_PROP_STANDARD_DEVIATION.0 as u32;
            *mapping = GRAPHICS_EFFECT_PROPERTY_MAPPING_DIRECT;
        }
        Ok(())
    }

    fn GetPropertyCount(&self) -> WinResult<u32> {
        Ok(3)
    }

    fn GetProperty(&self, index: u32) -> WinResult<IPropertyValue> {
        let val = match index as i32 {
            x if x == D2D1_GAUSSIANBLUR_PROP_STANDARD_DEVIATION.0 => {
                PropertyValue::CreateSingle(DEFAULT_BLUR_RADIUS)?
            }
            x if x == D2D1_GAUSSIANBLUR_PROP_OPTIMIZATION.0 => {
                PropertyValue::CreateUInt32(D2D1_GAUSSIANBLUR_OPTIMIZATION_BALANCED.0 as u32)?
            }
            x if x == D2D1_GAUSSIANBLUR_PROP_BORDER_MODE.0 => {
                PropertyValue::CreateUInt32(D2D1_BORDER_MODE_HARD_VAL)?
            }
            _ => return Err(windows::core::Error::from_hresult(E_INVALIDARG)),
        };
        val.cast()
    }

    fn GetSource(&self, index: u32) -> WinResult<IGraphicsEffectSource> {
        if index != 0 {
            return Err(windows::core::Error::from_hresult(E_INVALIDARG));
        }
        Ok(self.source.clone())
    }

    fn GetSourceCount(&self) -> WinResult<u32> {
        Ok(1)
    }
}

#[implement(IIterable<HSTRING>)]
struct SingleStringIterable {
    value: HSTRING,
}

impl IIterable_Impl<HSTRING> for SingleStringIterable_Impl {
    fn First(&self) -> WinResult<IIterator<HSTRING>> {
        Ok(SingleStringIterator {
            value: self.value.clone(),
            at_start: Cell::new(true),
        }
        .into())
    }
}

#[implement(IIterator<HSTRING>)]
struct SingleStringIterator {
    value: HSTRING,
    at_start: Cell<bool>,
}

impl IIterator_Impl<HSTRING> for SingleStringIterator_Impl {
    fn Current(&self) -> WinResult<HSTRING> {
        if self.at_start.get() {
            Ok(self.value.clone())
        } else {
            Err(windows::core::Error::from_hresult(E_INVALIDARG))
        }
    }

    fn HasCurrent(&self) -> WinResult<bool> {
        Ok(self.at_start.get())
    }

    fn MoveNext(&self) -> WinResult<bool> {
        if self.at_start.get() {
            self.at_start.set(false);
        }
        Ok(false)
    }

    fn GetMany(&self, items: &mut [HSTRING]) -> WinResult<u32> {
        if self.at_start.get() && !items.is_empty() {
            items[0] = self.value.clone();
            self.at_start.set(false);
            Ok(1)
        } else {
            Ok(0)
        }
    }
}

struct BlurSurface {
    layer: SpriteVisual,
    geometry: CompositionRoundedRectangleGeometry,
    bounds: RoundedBounds,
}

impl BlurSurface {
    fn place(&mut self, bounds: RoundedBounds) {
        if self.bounds == bounds {
            return;
        }
        let w = (bounds.right - bounds.left).max(0) as f32;
        let h = (bounds.bottom - bounds.top).max(0) as f32;
        let corner = 0.5 * bounds.diameter as f32;
        let _ = self.layer.SetOffset(Vector3 {
            X: bounds.left as f32,
            Y: bounds.top as f32,
            Z: 0.0,
        });
        let _ = self.layer.SetSize(Vector2 { X: w, Y: h });
        let _ = self.geometry.SetSize(Vector2 { X: w, Y: h });
        let _ = self.geometry.SetCornerRadius(Vector2 {
            X: corner,
            Y: corner,
        });
        self.bounds = bounds;
    }
}

pub struct WindowBlur {
    _queue: Option<DispatcherQueueController>,
    _compositor: Compositor,
    _target: DesktopWindowTarget,
    root: ContainerVisual,
    panel: BlurSurface,
    rail: BlurSurface,
    projection: PanelProjection,
    brush: CompositionEffectBrush,
    last_radius: f32,
    last_opacity: f32,
}

impl WindowBlur {
    pub fn init(hwnd: HWND) -> Option<Self> {
        let enabled: i32 = 1;
        let dwm_res = unsafe {
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_HOSTBACKDROPBRUSH,
                &enabled as *const _ as *const c_void,
                size_of::<i32>() as u32,
            )
        };
        if dwm_res.is_err() {
            return None;
        }

        let ro = unsafe { RoInitialize(RO_INIT_SINGLETHREADED) };
        if let Err(e) = ro {
            if e.code() != RPC_E_CHANGED_MODE {
                return None;
            }
        }

        let queue = if DispatcherQueue::GetForCurrentThread().is_err() {
            let opts = DispatcherQueueOptions {
                dwSize: size_of::<DispatcherQueueOptions>() as u32,
                threadType: DQTYPE_THREAD_CURRENT,
                apartmentType: DQTAT_COM_STA,
            };
            unsafe { CreateDispatcherQueueController(opts).ok() }
        } else {
            None
        };

        let compositor = Compositor::new().ok()?;
        let desktop_interop: ICompositorDesktopInterop = compositor.cast().ok()?;
        let target = unsafe { desktop_interop.CreateDesktopWindowTarget(hwnd, false).ok()? };

        let param = CompositionEffectSourceParameter::Create(&HSTRING::from("Backdrop")).ok()?;
        let source: IGraphicsEffectSource = param.cast().ok()?;
        let effect_obj: IGraphicsEffect = GaussianBlurEffect::new(source).into();
        let prop_names: IIterable<HSTRING> = SingleStringIterable {
            value: HSTRING::from("Gaussian.Radius"),
        }
        .into();

        let factory = compositor
            .CreateEffectFactoryWithProperties(&effect_obj, &prop_names)
            .ok()?;
        let brush = factory.CreateBrush().ok()?;
        let host_brush = compositor.CreateHostBackdropBrush().ok()?;
        brush
            .SetSourceParameter(&HSTRING::from("Backdrop"), &host_brush)
            .ok()?;

        let root = compositor.CreateContainerVisual().ok()?;
        root.SetOpacity(0.0).ok()?;

        let make_surface = || -> Option<BlurSurface> {
            let layer = compositor.CreateSpriteVisual().ok()?;
            layer.SetBrush(&brush).ok()?;
            let geometry = compositor.CreateRoundedRectangleGeometry().ok()?;
            let clip = compositor.CreateGeometricClipWithGeometry(&geometry).ok()?;
            layer.SetClip(&clip).ok()?;
            root.Children().ok()?.InsertAtTop(&layer).ok()?;
            Some(BlurSurface {
                layer,
                geometry,
                bounds: RoundedBounds::default(),
            })
        };

        let panel = make_surface()?;
        let rail = make_surface()?;
        target.SetRoot(&root).ok()?;

        Some(Self {
            _queue: queue,
            _compositor: compositor,
            _target: target,
            root,
            panel,
            rail,
            projection: PanelProjection::default(),
            brush,
            last_radius: -1.0,
            last_opacity: -1.0,
        })
    }

    pub fn update(&mut self, shape: &WindowShape, radius: f32, opacity: f32) {
        let geom_changed = self.panel.bounds != shape.panel;
        self.panel.place(shape.panel);
        self.rail.place(shape.rail);

        let plane = shape.projection;
        if geom_changed || self.projection != plane {
            let p = shape.panel;
            let x = (p.right - p.left) as f32 * 0.5;
            let y = (p.bottom - p.top) as f32 * 0.5;
            let dx = plane.depth_x;
            let dy = plane.depth_y;
            let w = 1.0 - dx * x - dy * y;
            let mat = Matrix4x4 {
                M11: plane.xx + x * dx,
                M12: plane.xy + y * dx,
                M13: 0.0,
                M14: dx,
                M21: plane.xy + x * dy,
                M22: plane.yy + y * dy,
                M23: 0.0,
                M24: dy,
                M31: 0.0,
                M32: 0.0,
                M33: 1.0,
                M34: 0.0,
                M41: x * w - plane.xx * x - plane.xy * y,
                M42: y * w - plane.xy * x - plane.yy * y,
                M43: 0.0,
                M44: w,
            };
            let _ = self.panel.layer.SetTransformMatrix(mat);
            self.projection = plane;
        }

        if (radius - self.last_radius).abs() > 1e-4 {
            if let Ok(props) = self.brush.Properties() {
                let _ = props.InsertScalar(&HSTRING::from("Gaussian.Radius"), radius);
            }
            self.last_radius = radius;
        }

        let clamped_op = opacity.clamp(0.0, 1.0);
        if (clamped_op - self.last_opacity).abs() > 1e-4 {
            let _ = self.root.SetOpacity(clamped_op);
            self.last_opacity = clamped_op;
        }
    }
}
