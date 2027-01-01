// SPDX-License-Identifier: Apache-2.0
//! D3D11 + DirectComposition + Direct2D 1.1 + HLSL shader pipeline unifying
//! PanelUI's `app.cpp` swapchain/shape, `backdrop.cpp`, `paneltilt.cpp`, and
//! `themereveal.cpp` in 100% pure Rust (zero external crates).

use crate::panel_math::{RoundedBounds, WindowShape};
use std::collections::HashMap;
use std::f32::consts::PI;
use std::ffi::c_void;
use std::mem::size_of;
use windows::core::{s, w, Interface, PCWSTR};
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_PIXEL_FORMAT, D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Bitmap1, ID2D1Device, ID2D1DeviceContext, ID2D1Factory, ID2D1Factory1,
    ID2D1StrokeStyle, D2D1_BITMAP_OPTIONS_CANNOT_DRAW, D2D1_BITMAP_OPTIONS_TARGET,
    D2D1_BITMAP_PROPERTIES1, D2D1_CAP_STYLE_ROUND, D2D1_DEVICE_CONTEXT_OPTIONS_NONE,
    D2D1_FACTORY_OPTIONS, D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_LINE_JOIN_ROUND,
    D2D1_STROKE_STYLE_PROPERTIES, D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE,
};
use windows::Win32::Graphics::Direct3D::Fxc::{D3DCompile, D3DCOMPILE_OPTIMIZATION_LEVEL3};
use windows::Win32::Graphics::Direct3D::{
    ID3DBlob, D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL_10_0,
    D3D_FEATURE_LEVEL_11_0, D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Buffer, ID3D11Device, ID3D11DeviceContext, ID3D11PixelShader,
    ID3D11RasterizerState, ID3D11RenderTargetView, ID3D11SamplerState, ID3D11ShaderResourceView,
    ID3D11Texture2D, ID3D11VertexShader, D3D11_BIND_CONSTANT_BUFFER, D3D11_BIND_RENDER_TARGET,
    D3D11_BIND_SHADER_RESOURCE, D3D11_BUFFER_DESC, D3D11_COMPARISON_NEVER,
    D3D11_CPU_ACCESS_WRITE, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_CULL_NONE,
    D3D11_FILL_SOLID, D3D11_FILTER_MIN_MAG_LINEAR_MIP_POINT, D3D11_FILTER_MIN_MAG_MIP_LINEAR,
    D3D11_MAPPED_SUBRESOURCE, D3D11_MAP_WRITE_DISCARD, D3D11_RASTERIZER_DESC,
    D3D11_SAMPLER_DESC, D3D11_SDK_VERSION, D3D11_SUBRESOURCE_DATA,
    D3D11_TEXTURE2D_DESC, D3D11_TEXTURE_ADDRESS_BORDER, D3D11_TEXTURE_ADDRESS_CLAMP,
    D3D11_USAGE_DEFAULT, D3D11_USAGE_DYNAMIC, D3D11_USAGE_IMMUTABLE, D3D11_VIEWPORT,
};
use windows::Win32::Graphics::DirectComposition::{
    DCompositionCreateDevice, IDCompositionDevice, IDCompositionTarget, IDCompositionVisual,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, IDWriteTextLayout,
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE,
    DWRITE_FONT_STYLE_ITALIC, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT,
    DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD,
    DWRITE_TEXT_METRICS, DWRITE_WORD_WRAPPING_NO_WRAP,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_UNKNOWN, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::{
    IDXGIAdapter, IDXGIDevice, IDXGIFactory2, IDXGISurface, IDXGISwapChain1,
    DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
    DXGI_USAGE_RENDER_TARGET_OUTPUT,
};
use windows::Win32::Graphics::Gdi::{
    CombineRgn, CreatePolygonRgn, CreateRectRgn, CreateRoundRectRgn, DeleteObject, SetWindowRgn,
    RGN_OR, WINDING,
};
use windows::core::HSTRING;

const BACKDROP_HLSL: &[u8] = br#"
cbuffer Params : register(b0)
{
    float2 gRes;
    float2 gTexel;
    float  gCenter;
    float  gSat;
    float2 gDir;
    float  gScale;
    uint   gPairs;
    float2 gPad;
    float4 gTaps[75];
};
Texture2D    gTex : register(t0);
SamplerState gSmp : register(s0);
struct VSOut { float4 pos : SV_POSITION; float2 uv : TEXCOORD0; };
VSOut VSMain(uint id : SV_VertexID)
{
    VSOut o;
    float2 uv = float2((id << 1) & 2, id & 2);
    o.uv  = uv;
    o.pos = float4(uv * float2(2.0, -2.0) + float2(-1.0, 1.0), 0.0, 1.0);
    return o;
}
float3 Lerp3(float3 a, float3 b, float t) { return a + (b - a) * t; }
float SpotAlpha(float2 p, float2 center, float2 radii, float fade)
{
    float2 d = (p - center) / max(radii, float2(1.0, 1.0));
    return saturate(1.0 - length(d) / fade);
}
float4 PSWallpaper(VSOut i) : SV_TARGET
{
    float2 sz  = gRes;
    float2 p   = i.uv * sz;
    float  sc  = max(gScale, 0.5);
    float  ang = radians(158.0);
    float2 dir = float2(sin(ang), -cos(ang));
    float2 c   = sz * 0.5;
    float  rng = abs(sz.x * dir.x) + abs(sz.y * dir.y);
    float  t   = saturate(dot(p - c, dir) / max(rng, 1.0) + 0.5);
    float3 col = Lerp3(float3(0.0392, 0.0510, 0.0706),
                       float3(0.0235, 0.0314, 0.0471), saturate(t / 0.52));
    col = Lerp3(col, float3(0.0157, 0.0196, 0.0314), saturate((t - 0.52) / 0.48));
    float a4 = SpotAlpha(p, sz * float2(0.10, 1.08), float2(800, 520) * sc, 0.58);
    col = lerp(col, float3(0.137, 0.133, 0.196), a4);
    float a3 = SpotAlpha(p, sz * float2(0.72, 1.18), float2(1000, 700) * sc, 0.60);
    col = lerp(col, float3(0.0627, 0.1020, 0.1490), a3);
    float a2 = SpotAlpha(p, sz * float2(0.86, -0.06), float2(900, 560) * sc, 0.56);
    col = lerp(col, float3(0.3020, 0.2270, 0.1330), a2);
    float a1 = SpotAlpha(p, sz * float2(0.16, -0.12), float2(1100, 620) * sc, 0.60);
    col = lerp(col, float3(0.1686, 0.2353, 0.3216), a1);
    return float4(col, 1.0);
}
float4 PSDown(VSOut i) : SV_TARGET
{
    float2 o = gTexel * 0.5;
    float4 c = gTex.Sample(gSmp, i.uv + float2(-o.x, -o.y))
             + gTex.Sample(gSmp, i.uv + float2( o.x, -o.y))
             + gTex.Sample(gSmp, i.uv + float2(-o.x,  o.y))
             + gTex.Sample(gSmp, i.uv + float2( o.x,  o.y));
    return c * 0.25;
}
float4 PSBlur(VSOut i) : SV_TARGET
{
    float4 c = gTex.SampleLevel(gSmp, i.uv, 0) * gCenter;
    [loop]
    for (uint k = 0; k < gPairs; ++k)
    {
        float2 off = gTexel * gDir * gTaps[k].x;
        c += (gTex.SampleLevel(gSmp, i.uv - off, 0) +
              gTex.SampleLevel(gSmp, i.uv + off, 0)) * gTaps[k].y;
    }
    float lum = dot(c.rgb, float3(0.2126, 0.7152, 0.0722));
    c.rgb = lerp(float3(lum, lum, lum), c.rgb, gSat);
    return c;
}
"#;

const TILT_HLSL: &[u8] = br#"
cbuffer Plane : register(b0) {
    float2 center; float2 invSize;
    float3 plane; float cornerRadius;
    float2 depth; float2 halfSize;
    float2 lighting; float bevelWidth; float padding;
};
Texture2D panel : register(t0);
SamplerState linearBorder : register(s0);
float4 VS(uint vertex : SV_VertexID) : SV_POSITION {
    float2 uv = float2((vertex << 1) & 2, vertex & 2);
    return float4(uv * float2(2, -2) + float2(-1, 1), 0, 1);
}
float4 PS(float4 position : SV_POSITION) : SV_TARGET {
    float2 delta = position.xy - center;
    float2 local = float2(plane.z*delta.x - plane.y*delta.y, plane.x*delta.y - plane.y*delta.x);
    float w = plane.x*plane.z - plane.y*plane.y - dot(depth, local);
    if (w <= 0) return 0;
    local /= w;
    float2 inset = halfSize - abs(local);
    float edgeDist = min(inset.x, inset.y);
    float4 color = panel.SampleLevel(linearBorder, (center + local) * invSize, 0);
    if (edgeDist < cornerRadius + bevelWidth + 2.0f) {
        float2 q = cornerRadius - inset;
        float2 corner = max(q, 0);
        float arc = length(corner);
        float distanceInside = cornerRadius - arc - min(max(q.x, q.y), 0);
        float edgeAA = smoothstep(-0.85f, 0.85f, distanceInside);
        color *= edgeAA;
        if (color.a > 0) {
            float rim = 1 - smoothstep(0, bevelWidth, max(distanceInside, 0));
            rim = pow(saturate(rim), 1.35f);
            float2 normal = arc > 0.001f ? corner / max(arc, 0.001f) :
                            (q.x > q.y ? float2(1,0) : float2(0,1));
            float light = dot(normal * sign(local), lighting) * rim;
            color.rgb = lerp(color.rgb, color.a * float3(0.95f, 0.97f, 1.00f), saturate(light) * 0.34f);
            color.rgb *= 1 - saturate(-light) * 0.24f;
        }
    }
    return color;
}
"#;

const REVEAL_HLSL: &[u8] = br#"
cbuffer Wave : register(b0) { float2 origin; float radius; float feather; };
Texture2D oldFrame : register(t0);
Texture2D newFrame : register(t1);
float4 VS(uint vertex : SV_VertexID) : SV_POSITION {
    float2 uv = float2((vertex << 1) & 2, vertex & 2);
    return float4(uv * float2(2, -2) + float2(-1, 1), 0, 1);
}
float4 PS(float4 p : SV_POSITION) : SV_TARGET {
    float dist = distance(p.xy, origin);
    float fw = max(feather, 1.0f);
    float u = (dist - radius) / fw;
    float band = exp(-(u * u));
    int3 pixel = int3(p.xy, 0);
    float inside = 1.0f - smoothstep(radius - fw, radius + fw, dist);
    float4 outC = lerp(oldFrame.Load(pixel), newFrame.Load(pixel), inside);
    outC.rgb = saturate(outC.rgb + band * outC.a * 0.12f);
    return outC;
}
"#;

#[repr(C)]
#[derive(Clone, Copy)]
struct BackdropParams {
    res: [f32; 2],
    texel: [f32; 2],
    center: f32,
    sat: f32,
    dir: [f32; 2],
    scale: f32,
    pairs: u32,
    pad: [f32; 2],
    taps: [[f32; 4]; 75],
}

impl Default for BackdropParams {
    fn default() -> Self {
        Self {
            res: [0.0; 2],
            texel: [0.0; 2],
            center: 0.0,
            sat: 1.0,
            dir: [0.0; 2],
            scale: 1.0,
            pairs: 0,
            pad: [0.0; 2],
            taps: [[0.0; 4]; 75],
        }
    }
}

fn build_gaussian(p: &mut BackdropParams, sigma: f32) {
    let radius = (3.0 * sigma).ceil() as i32;
    let exponent = -0.5 / (sigma * sigma);
    p.pairs = 0;
    let mut sum = 1.0f32;
    let mut i = 1i32;
    while i <= radius && (p.pairs as usize) < 75 {
        let a = (exponent * (i * i) as f32).exp();
        let b = if i + 1 <= radius {
            (exponent * ((i + 1) * (i + 1)) as f32).exp()
        } else {
            0.0
        };
        if a + b == 0.0 {
            break;
        }
        let idx = p.pairs as usize;
        p.taps[idx][0] = i as f32 + b / (a + b);
        p.taps[idx][1] = a + b;
        sum += 2.0 * p.taps[idx][1];
        p.pairs += 1;
        i += 2;
    }
    p.center = 1.0 / sum;
    for k in 0..p.pairs as usize {
        p.taps[k][1] *= p.center;
    }
}

fn compile_shader(src: &[u8], entry: windows::core::PCSTR, target: windows::core::PCSTR) -> Result<ID3DBlob, String> {
    let mut blob: Option<ID3DBlob> = None;
    let mut err: Option<ID3DBlob> = None;
    let res = unsafe {
        D3DCompile(
            src.as_ptr() as *const c_void,
            src.len(),
            None,
            None,
            None,
            entry,
            target,
            D3DCOMPILE_OPTIMIZATION_LEVEL3,
            0,
            &mut blob,
            Some(&mut err),
        )
    };
    if let Err(e) = res {
        let msg = if let Some(eb) = err {
            let ptr = unsafe { eb.GetBufferPointer() as *const u8 };
            let sz = unsafe { eb.GetBufferSize() };
            String::from_utf8_lossy(unsafe { std::slice::from_raw_parts(ptr, sz) }).into_owned()
        } else {
            e.to_string()
        };
        return Err(format!("HLSL compile error: {msg}"));
    }
    blob.ok_or_else(|| "D3DCompile returned null blob".to_owned())
}

fn blob_bytes(blob: &ID3DBlob) -> &[u8] {
    unsafe {
        std::slice::from_raw_parts(
            blob.GetBufferPointer() as *const u8,
            blob.GetBufferSize(),
        )
    }
}

fn make_rt_f16(
    device: &ID3D11Device,
    w: u32,
    h: u32,
) -> Option<(ID3D11Texture2D, ID3D11RenderTargetView, ID3D11ShaderResourceView)> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: w.max(4),
        Height: h.max(4),
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_R16G16B16A16_FLOAT,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
        CPUAccessFlags: 0,
        MiscFlags: 0,
    };
    unsafe {
        let mut tex: Option<ID3D11Texture2D> = None;
        device.CreateTexture2D(&desc, None, Some(&mut tex)).ok()?;
        let tex = tex?;
        let mut rtv: Option<ID3D11RenderTargetView> = None;
        device.CreateRenderTargetView(&tex, None, Some(&mut rtv)).ok()?;
        let mut srv: Option<ID3D11ShaderResourceView> = None;
        device.CreateShaderResourceView(&tex, None, Some(&mut srv)).ok()?;
        Some((tex, rtv?, srv?))
    }
}

pub struct SurfaceTarget {
    pub tex: ID3D11Texture2D,
    pub rtv: ID3D11RenderTargetView,
    pub srv: Option<ID3D11ShaderResourceView>,
    pub d2d_bmp: ID2D1Bitmap1,
}

fn create_d2d_target_bitmap(d2d_ctx: &ID2D1DeviceContext, tex: &ID3D11Texture2D) -> Result<ID2D1Bitmap1, String> {
    let dxgi_surface: IDXGISurface = tex.cast().map_err(|e| format!("IDXGISurface cast: {e}"))?;
    let props = D2D1_BITMAP_PROPERTIES1 {
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        dpiX: 96.0,
        dpiY: 96.0,
        bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
        colorContext: std::mem::ManuallyDrop::new(None),
    };
    unsafe {
        d2d_ctx
            .CreateBitmapFromDxgiSurface(&dxgi_surface, Some(&props))
            .map_err(|e| format!("CreateBitmapFromDxgiSurface: {e}"))
    }
}

fn create_bgra_surface(
    device: &ID3D11Device,
    d2d_ctx: &ID2D1DeviceContext,
    w: u32,
    h: u32,
) -> Result<SurfaceTarget, String> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: w.max(1),
        Height: h.max(1),
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
        CPUAccessFlags: 0,
        MiscFlags: 0,
    };
    let (tex, rtv, srv) = unsafe {
        let mut tex: Option<ID3D11Texture2D> = None;
        device
            .CreateTexture2D(&desc, None, Some(&mut tex))
            .map_err(|e| format!("CreateTexture2D: {e}"))?;
        let tex = tex.ok_or("null texture")?;
        let mut rtv: Option<ID3D11RenderTargetView> = None;
        device
            .CreateRenderTargetView(&tex, None, Some(&mut rtv))
            .map_err(|e| format!("CreateRTV: {e}"))?;
        let mut srv: Option<ID3D11ShaderResourceView> = None;
        device
            .CreateShaderResourceView(&tex, None, Some(&mut srv))
            .map_err(|e| format!("CreateSRV: {e}"))?;
        (tex, rtv.ok_or("null rtv")?, srv.ok_or("null srv")?)
    };
    let d2d_bmp = create_d2d_target_bitmap(d2d_ctx, &tex)?;
    Ok(SurfaceTarget {
        tex,
        rtv,
        srv: Some(srv),
        d2d_bmp,
    })
}

pub struct BackdropPipeline {
    vs: ID3D11VertexShader,
    ps_wall: ID3D11PixelShader,
    ps_down: ID3D11PixelShader,
    ps_blur: ID3D11PixelShader,
    cb: ID3D11Buffer,
    sampler: ID3D11SamplerState,
    raster: ID3D11RasterizerState,

    wall: Option<(ID3D11Texture2D, ID3D11RenderTargetView, ID3D11ShaderResourceView)>,
    half: Option<(ID3D11Texture2D, ID3D11RenderTargetView, ID3D11ShaderResourceView)>,
    blur_a: Option<(ID3D11Texture2D, ID3D11RenderTargetView, ID3D11ShaderResourceView)>,
    blur_b: Option<(ID3D11Texture2D, ID3D11RenderTargetView, ID3D11ShaderResourceView)>,
    blur_d2d: Option<ID2D1Bitmap1>,
    blur_is_wall: bool,

    source_ready: bool,
    half_ready: bool,
    cached_radius: f32,
    cached_sat: f32,
    width: u32,
    height: u32,
}

impl BackdropPipeline {
    fn new(device: &ID3D11Device) -> Result<Self, String> {
        let vs_blob = compile_shader(BACKDROP_HLSL, s!("VSMain"), s!("vs_5_0"))?;
        let ps_wall_blob = compile_shader(BACKDROP_HLSL, s!("PSWallpaper"), s!("ps_5_0"))?;
        let ps_down_blob = compile_shader(BACKDROP_HLSL, s!("PSDown"), s!("ps_5_0"))?;
        let ps_blur_blob = compile_shader(BACKDROP_HLSL, s!("PSBlur"), s!("ps_5_0"))?;

        let (vs, ps_wall, ps_down, ps_blur, cb, sampler, raster) = unsafe {
            let mut vs = None;
            device.CreateVertexShader(blob_bytes(&vs_blob), None, Some(&mut vs)).map_err(|e| e.to_string())?;
            let mut ps_wall = None;
            device.CreatePixelShader(blob_bytes(&ps_wall_blob), None, Some(&mut ps_wall)).map_err(|e| e.to_string())?;
            let mut ps_down = None;
            device.CreatePixelShader(blob_bytes(&ps_down_blob), None, Some(&mut ps_down)).map_err(|e| e.to_string())?;
            let mut ps_blur = None;
            device.CreatePixelShader(blob_bytes(&ps_blur_blob), None, Some(&mut ps_blur)).map_err(|e| e.to_string())?;

            let bd = D3D11_BUFFER_DESC {
                ByteWidth: size_of::<BackdropParams>() as u32,
                Usage: D3D11_USAGE_DYNAMIC,
                BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
                CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
                ..Default::default()
            };
            let mut cb = None;
            device.CreateBuffer(&bd, None, Some(&mut cb)).map_err(|e| e.to_string())?;

            let sd = D3D11_SAMPLER_DESC {
                Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
                AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                MaxLOD: f32::MAX,
                ..Default::default()
            };
            let mut sampler = None;
            device.CreateSamplerState(&sd, Some(&mut sampler)).map_err(|e| e.to_string())?;

            let rd = D3D11_RASTERIZER_DESC {
                FillMode: D3D11_FILL_SOLID,
                CullMode: D3D11_CULL_NONE,
                DepthClipEnable: true.into(),
                ..Default::default()
            };
            let mut raster = None;
            device.CreateRasterizerState(&rd, Some(&mut raster)).map_err(|e| e.to_string())?;

            (
                vs.ok_or("null vs")?,
                ps_wall.ok_or("null ps_wall")?,
                ps_down.ok_or("null ps_down")?,
                ps_blur.ok_or("null ps_blur")?,
                cb.ok_or("null cb")?,
                sampler.ok_or("null sampler")?,
                raster.ok_or("null raster")?,
            )
        };

        Ok(Self {
            vs,
            ps_wall,
            ps_down,
            ps_blur,
            cb,
            sampler,
            raster,
            wall: None,
            half: None,
            blur_a: None,
            blur_b: None,
            blur_d2d: None,
            blur_is_wall: false,
            source_ready: false,
            half_ready: false,
            cached_radius: -1.0,
            cached_sat: 1.0,
            width: 0,
            height: 0,
        })
    }

    pub fn release_targets(&mut self) {
        self.wall = None;
        self.half = None;
        self.blur_a = None;
        self.blur_b = None;
        self.blur_d2d = None;
        self.source_ready = false;
        self.half_ready = false;
        self.cached_radius = -1.0;
        self.width = 0;
        self.height = 0;
    }

    pub fn render(
        &mut self,
        device: &ID3D11Device,
        ctx: &ID3D11DeviceContext,
        d2d_ctx: &ID2D1DeviceContext,
        w: u32,
        h: u32,
        blur_radius: f32,
        sat: f32,
    ) -> Option<ID2D1Bitmap1> {
        let w = w.max(4);
        let h = h.max(4);
        if self.width != w || self.height != h {
            self.release_targets();
            self.width = w;
            self.height = h;
            self.wall = make_rt_f16(device, w, h);
        }
        let blur_radius = blur_radius.clamp(0.0, 100.0);
        let sat = if sat <= 0.0 { 1.0 } else { sat };
        if self.source_ready
            && (blur_radius - self.cached_radius).abs() < 1e-4
            && (sat - self.cached_sat).abs() < 1e-4
            && self.blur_d2d.is_some()
        {
            return self.blur_d2d.clone();
        }
        let wall_ref = self.wall.as_ref()?;
        let qw = w.div_ceil(2);
        let qh = h.div_ceil(2);
        if blur_radius > 0.0 && self.blur_b.is_none() {
            self.half = make_rt_f16(device, qw, qh);
            self.blur_a = make_rt_f16(device, qw, qh);
            self.blur_b = make_rt_f16(device, qw, qh);
            if self.half.is_none() || self.blur_a.is_none() || self.blur_b.is_none() {
                return None;
            }
        }

        unsafe {
            ctx.IASetInputLayout(None);
            ctx.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            ctx.VSSetShader(&self.vs, None);
            ctx.VSSetConstantBuffers(0, Some(&[Some(self.cb.clone())]));
            ctx.PSSetConstantBuffers(0, Some(&[Some(self.cb.clone())]));
            ctx.OMSetBlendState(None, None, 0xFFFFFFFF);
            ctx.OMSetDepthStencilState(None, 0);
            ctx.RSSetState(&self.raster);
            ctx.PSSetSamplers(0, Some(&[Some(self.sampler.clone())]));

            let mut params = BackdropParams::default();
            let draw_pass = |shader: &ID3D11PixelShader,
                             input: Option<&ID3D11ShaderResourceView>,
                             output: &ID3D11RenderTargetView,
                             tw: u32,
                             th: u32,
                             p: &mut BackdropParams|
             -> bool {
                ctx.PSSetShaderResources(0, Some(&[None]));
                ctx.OMSetRenderTargets(Some(&[Some(output.clone())]), None);
                let vp = D3D11_VIEWPORT {
                    TopLeftX: 0.0,
                    TopLeftY: 0.0,
                    Width: tw as f32,
                    Height: th as f32,
                    MinDepth: 0.0,
                    MaxDepth: 1.0,
                };
                ctx.RSSetViewports(Some(&[vp]));
                p.res = [tw as f32, th as f32];
                let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
                if ctx.Map(&self.cb, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut mapped)).is_err() {
                    return false;
                }
                std::ptr::copy_nonoverlapping(p as *const BackdropParams, mapped.pData as *mut BackdropParams, 1);
                ctx.Unmap(&self.cb, 0);
                ctx.PSSetShader(shader, None);
                ctx.PSSetShaderResources(0, Some(&[input.cloned()]));
                ctx.Draw(3, 0);
                true
            };

            if !self.source_ready {
                params.texel = [1.0 / w as f32, 1.0 / h as f32];
                if !draw_pass(&self.ps_wall, None, &wall_ref.1, w, h, &mut params) {
                    return None;
                }
                self.source_ready = true;
            }

            let out_tex = if blur_radius == 0.0 {
                if !self.blur_is_wall {
                    self.blur_d2d = None;
                    self.blur_is_wall = true;
                }
                wall_ref.0.clone()
            } else {
                build_gaussian(&mut params, blur_radius * 0.5);
                let half_ref = self.half.as_ref()?;
                let a_ref = self.blur_a.as_ref()?;
                let b_ref = self.blur_b.as_ref()?;
                if !self.half_ready {
                    params.texel = [1.0 / w as f32, 1.0 / h as f32];
                    if !draw_pass(&self.ps_down, Some(&wall_ref.2), &half_ref.1, qw, qh, &mut params) {
                        return None;
                    }
                    self.half_ready = true;
                }
                params.texel = [1.0 / qw as f32, 1.0 / qh as f32];
                params.dir = [1.0, 0.0];
                if !draw_pass(&self.ps_blur, Some(&half_ref.2), &a_ref.1, qw, qh, &mut params) {
                    return None;
                }
                params.dir = [0.0, 1.0];
                params.sat = sat;
                if !draw_pass(&self.ps_blur, Some(&a_ref.2), &b_ref.1, qw, qh, &mut params) {
                    return None;
                }
                if self.blur_is_wall {
                    self.blur_d2d = None;
                    self.blur_is_wall = false;
                }
                b_ref.0.clone()
            };

            ctx.PSSetShaderResources(0, Some(&[None]));
            ctx.OMSetRenderTargets(None, None);

            if self.blur_d2d.is_none() {
                if let Ok(surf) = out_tex.cast::<IDXGISurface>() {
                    let props = D2D1_BITMAP_PROPERTIES1 {
                        pixelFormat: D2D1_PIXEL_FORMAT {
                            format: DXGI_FORMAT_R16G16B16A16_FLOAT,
                            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                        },
                        dpiX: 96.0,
                        dpiY: 96.0,
                        bitmapOptions: windows::Win32::Graphics::Direct2D::D2D1_BITMAP_OPTIONS_NONE,
                        colorContext: std::mem::ManuallyDrop::new(None),
                    };
                    self.blur_d2d = d2d_ctx.CreateBitmapFromDxgiSurface(&surf, Some(&props)).ok();
                }
            }
            self.cached_radius = blur_radius;
            self.cached_sat = sat;
            self.blur_d2d.clone()
        }
    }
}

pub struct TiltPipeline {
    vs: ID3D11VertexShader,
    ps: ID3D11PixelShader,
    cb: ID3D11Buffer,
    sampler: ID3D11SamplerState,
    raster: ID3D11RasterizerState,
}

impl TiltPipeline {
    fn new(device: &ID3D11Device) -> Result<Self, String> {
        let vs_b = compile_shader(TILT_HLSL, s!("VS"), s!("vs_4_0"))?;
        let ps_b = compile_shader(TILT_HLSL, s!("PS"), s!("ps_4_0"))?;
        unsafe {
            let mut vs = None;
            device.CreateVertexShader(blob_bytes(&vs_b), None, Some(&mut vs)).map_err(|e| e.to_string())?;
            let mut ps = None;
            device.CreatePixelShader(blob_bytes(&ps_b), None, Some(&mut ps)).map_err(|e| e.to_string())?;
            let bd = D3D11_BUFFER_DESC {
                ByteWidth: 16 * size_of::<f32>() as u32,
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
                ..Default::default()
            };
            let mut cb = None;
            device.CreateBuffer(&bd, None, Some(&mut cb)).map_err(|e| e.to_string())?;
            let sd = D3D11_SAMPLER_DESC {
                Filter: D3D11_FILTER_MIN_MAG_LINEAR_MIP_POINT,
                AddressU: D3D11_TEXTURE_ADDRESS_BORDER,
                AddressV: D3D11_TEXTURE_ADDRESS_BORDER,
                AddressW: D3D11_TEXTURE_ADDRESS_BORDER,
                ComparisonFunc: D3D11_COMPARISON_NEVER,
                MaxAnisotropy: 1,
                ..Default::default()
            };
            let mut sampler = None;
            device.CreateSamplerState(&sd, Some(&mut sampler)).map_err(|e| e.to_string())?;
            let rd = D3D11_RASTERIZER_DESC {
                FillMode: D3D11_FILL_SOLID,
                CullMode: D3D11_CULL_NONE,
                DepthClipEnable: true.into(),
                ..Default::default()
            };
            let mut raster = None;
            device.CreateRasterizerState(&rd, Some(&mut raster)).map_err(|e| e.to_string())?;
            Ok(Self {
                vs: vs.ok_or("null tilt vs")?,
                ps: ps.ok_or("null tilt ps")?,
                cb: cb.ok_or("null tilt cb")?,
                sampler: sampler.ok_or("null tilt sampler")?,
                raster: raster.ok_or("null tilt raster")?,
            })
        }
    }

    pub fn project(
        &self,
        ctx: &ID3D11DeviceContext,
        src_srv: &ID3D11ShaderResourceView,
        target_rtv: &ID3D11RenderTargetView,
        w: u32,
        h: u32,
        shape: &WindowShape,
    ) {
        let center = shape.center();
        let plane = shape.projection;
        let half_w = ((shape.panel.right - shape.panel.left) as f32 * 0.5).max(1.0);
        let half_h = ((shape.panel.bottom - shape.panel.top) as f32 * 0.5).max(1.0);
        let light_scale = (1.45 / 0.258_819_05) * half_w.max(half_h);
        let bevel = 6.8 * (half_w / 415.0).min(half_h / 280.0);
        let params: [f32; 16] = [
            center.0,
            center.1,
            1.0 / w.max(1) as f32,
            1.0 / h.max(1) as f32,
            plane.xx,
            plane.xy,
            plane.yy,
            shape.panel.diameter as f32 * 0.5,
            plane.depth_x,
            plane.depth_y,
            half_w,
            half_h,
            plane.depth_x * light_scale,
            plane.depth_y * light_scale,
            bevel,
            0.0,
        ];
        unsafe {
            ctx.UpdateSubresource(&self.cb, 0, None, params.as_ptr() as *const c_void, 0, 0);
            ctx.OMSetRenderTargets(Some(&[Some(target_rtv.clone())]), None);
            ctx.OMSetBlendState(None, None, 0xFFFFFFFF);
            ctx.OMSetDepthStencilState(None, 0);
            ctx.RSSetState(&self.raster);
            let vp = D3D11_VIEWPORT {
                TopLeftX: 0.0,
                TopLeftY: 0.0,
                Width: w as f32,
                Height: h as f32,
                MinDepth: 0.0,
                MaxDepth: 1.0,
            };
            ctx.RSSetViewports(Some(&[vp]));
            ctx.IASetInputLayout(None);
            ctx.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            ctx.VSSetShader(&self.vs, None);
            ctx.PSSetShader(&self.ps, None);
            ctx.PSSetConstantBuffers(0, Some(&[Some(self.cb.clone())]));
            ctx.PSSetSamplers(0, Some(&[Some(self.sampler.clone())]));
            ctx.PSSetShaderResources(0, Some(&[Some(src_srv.clone())]));
            ctx.Draw(3, 0);
            ctx.PSSetShaderResources(0, Some(&[None]));
            ctx.OMSetRenderTargets(None, None);
        }
    }
}

pub struct ThemeRevealPipeline {
    vs: ID3D11VertexShader,
    ps: ID3D11PixelShader,
    cb: ID3D11Buffer,
    raster: ID3D11RasterizerState,

    prev_tex: Option<ID3D11Texture2D>,
    prev_srv: Option<ID3D11ShaderResourceView>,
    next_surf: Option<SurfaceTarget>,

    active: bool,
    origin: (f32, f32),
    size: (f32, f32),
    started: f64,
    duration: f32,
    progress: f32,
    reach: f32,
}

impl ThemeRevealPipeline {
    fn new(device: &ID3D11Device) -> Result<Self, String> {
        let vs_b = compile_shader(REVEAL_HLSL, s!("VS"), s!("vs_4_0"))?;
        let ps_b = compile_shader(REVEAL_HLSL, s!("PS"), s!("ps_4_0"))?;
        unsafe {
            let mut vs = None;
            device.CreateVertexShader(blob_bytes(&vs_b), None, Some(&mut vs)).map_err(|e| e.to_string())?;
            let mut ps = None;
            device.CreatePixelShader(blob_bytes(&ps_b), None, Some(&mut ps)).map_err(|e| e.to_string())?;
            let bd = D3D11_BUFFER_DESC {
                ByteWidth: 4 * size_of::<f32>() as u32,
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
                ..Default::default()
            };
            let mut cb = None;
            device.CreateBuffer(&bd, None, Some(&mut cb)).map_err(|e| e.to_string())?;
            let rd = D3D11_RASTERIZER_DESC {
                FillMode: D3D11_FILL_SOLID,
                CullMode: D3D11_CULL_NONE,
                DepthClipEnable: true.into(),
                ..Default::default()
            };
            let mut raster = None;
            device.CreateRasterizerState(&rd, Some(&mut raster)).map_err(|e| e.to_string())?;
            Ok(Self {
                vs: vs.ok_or("null reveal vs")?,
                ps: ps.ok_or("null reveal ps")?,
                cb: cb.ok_or("null reveal cb")?,
                raster: raster.ok_or("null reveal raster")?,
                prev_tex: None,
                prev_srv: None,
                next_surf: None,
                active: false,
                origin: (0.0, 0.0),
                size: (0.0, 0.0),
                started: 0.0,
                duration: 0.0,
                progress: 0.0,
                reach: 0.0,
            })
        }
    }

    pub fn is_active(&self) -> bool {
        self.active
    }

    pub fn cancel(&mut self) {
        self.active = false;
        self.next_surf = None;
        self.prev_srv = None;
        self.prev_tex = None;
    }

    pub fn advance(&mut self, now: f64, animate: bool) {
        if !self.active {
            return;
        }
        self.progress = ((now - self.started) / self.duration.max(0.001) as f64) as f32;
        if !animate || self.progress >= 1.0 {
            self.cancel();
        }
    }

    pub fn next_target(&self) -> Option<&SurfaceTarget> {
        if self.active {
            self.next_surf.as_ref()
        } else {
            None
        }
    }

    pub fn start(
        &mut self,
        device: &ID3D11Device,
        ctx: &ID3D11DeviceContext,
        d2d_ctx: &ID2D1DeviceContext,
        displayed_tex: &ID3D11Texture2D,
        shape: &WindowShape,
        origin: (f32, f32),
        size: (f32, f32),
        now: f64,
        duration: f32,
    ) {
        if self.active || duration <= 0.0 {
            return;
        }
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        unsafe { displayed_tex.GetDesc(&mut desc) };
        desc.MiscFlags = 0;
        desc.BindFlags = D3D11_BIND_SHADER_RESOURCE.0 as u32;

        let prev = unsafe {
            let mut t: Option<ID3D11Texture2D> = None;
            if device.CreateTexture2D(&desc, None, Some(&mut t)).is_err() {
                return;
            }
            let t = match t {
                Some(v) => v,
                None => return,
            };
            let mut s: Option<ID3D11ShaderResourceView> = None;
            if device.CreateShaderResourceView(&t, None, Some(&mut s)).is_err() {
                return;
            }
            (t, match s { Some(v) => v, None => return })
        };
        let Ok(next_surf) = create_bgra_surface(device, d2d_ctx, desc.Width, desc.Height) else {
            return;
        };

        unsafe {
            ctx.OMSetRenderTargets(None, None);
            ctx.CopyResource(&prev.0, displayed_tex);
        }

        let mut reach = 0.0f32;
        for x in [shape.panel.left, shape.panel.right] {
            for y in [shape.panel.top, shape.panel.bottom] {
                let pt = shape.map((x as f32, y as f32), false);
                reach = reach.max((pt.0 - origin.0).hypot(pt.1 - origin.1));
            }
        }
        let mut include = |b: &RoundedBounds| {
            if b.is_empty() {
                return;
            }
            let dx = (origin.0 - b.left as f32).abs().max((origin.0 - b.right as f32).abs());
            let dy = (origin.1 - b.top as f32).abs().max((origin.1 - b.bottom as f32).abs());
            reach = reach.max(dx.hypot(dy));
        };
        include(&shape.rail);
        for h in &shape.hints {
            include(h);
        }

        self.prev_tex = Some(prev.0);
        self.prev_srv = Some(prev.1);
        self.next_surf = Some(next_surf);
        self.origin = origin;
        self.size = size;
        self.started = now;
        self.duration = duration;
        self.progress = 0.0;
        self.reach = reach;
        self.active = true;
    }

    pub fn composite(&self, ctx: &ID3D11DeviceContext, target_rtv: &ID3D11RenderTargetView) {
        if !self.active {
            return;
        }
        let (Some(prev_srv), Some(next_srv)) = (
            self.prev_srv.as_ref(),
            self.next_surf.as_ref().and_then(|s| s.srv.as_ref()),
        ) else {
            return;
        };
        let t = self.progress * self.progress * (3.0 - 2.0 * self.progress);
        let feather = (self.reach * 0.004).max(1.5);
        let params: [f32; 4] = [
            self.origin.0,
            self.origin.1,
            (self.reach + 2.0 * feather) * t - feather,
            feather,
        ];
        unsafe {
            ctx.UpdateSubresource(&self.cb, 0, None, params.as_ptr() as *const c_void, 0, 0);
            ctx.OMSetRenderTargets(Some(&[Some(target_rtv.clone())]), None);
            ctx.OMSetBlendState(None, None, 0xFFFFFFFF);
            ctx.OMSetDepthStencilState(None, 0);
            ctx.RSSetState(&self.raster);
            let vp = D3D11_VIEWPORT {
                TopLeftX: 0.0,
                TopLeftY: 0.0,
                Width: self.size.0,
                Height: self.size.1,
                MinDepth: 0.0,
                MaxDepth: 1.0,
            };
            ctx.RSSetViewports(Some(&[vp]));
            ctx.IASetInputLayout(None);
            ctx.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            ctx.VSSetShader(&self.vs, None);
            ctx.PSSetShader(&self.ps, None);
            ctx.PSSetConstantBuffers(0, Some(&[Some(self.cb.clone())]));
            ctx.PSSetShaderResources(0, Some(&[Some(prev_srv.clone()), Some(next_srv.clone())]));
            ctx.Draw(3, 0);
            ctx.PSSetShaderResources(0, Some(&[None, None]));
            ctx.OMSetRenderTargets(None, None);
        }
    }
}

pub struct PanelGfx {
    pub device: ID3D11Device,
    pub d3d_ctx: ID3D11DeviceContext,
    pub swap: IDXGISwapChain1,
    _comp_dev: IDCompositionDevice,
    _comp_target: IDCompositionTarget,
    _comp_visual: IDCompositionVisual,
    pub d2d_factory: ID2D1Factory1,
    _d2d_device: ID2D1Device,
    pub d2d_ctx: ID2D1DeviceContext,
    pub dwrite: IDWriteFactory,
    pub round_stroke: Option<ID2D1StrokeStyle>,

    pub backbuffer: Option<SurfaceTarget>,
    pub panel_surface: Option<SurfaceTarget>,
    pub width: u32,
    pub height: u32,

    pub backdrop: BackdropPipeline,
    pub tilt: TiltPipeline,
    pub reveal: ThemeRevealPipeline,

    noise_bmp: Option<ID2D1Bitmap1>,
    hover_light_bmp: Option<ID2D1Bitmap1>,
    fmt_cache: HashMap<(u8, u16, u16, bool), IDWriteTextFormat>,
}

impl PanelGfx {
    pub fn new(hwnd: HWND, init_w: u32, init_h: u32) -> Result<Self, String> {
        let levels = [D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_10_0];
        let mut device: Option<ID3D11Device> = None;
        let mut d3d_ctx: Option<ID3D11DeviceContext> = None;
        let hw = unsafe {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                None,
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                Some(&levels),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut d3d_ctx),
            )
        };
        if hw.is_err() {
            unsafe {
                D3D11CreateDevice(
                    None,
                    D3D_DRIVER_TYPE_WARP,
                    None,
                    D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                    Some(&levels),
                    D3D11_SDK_VERSION,
                    Some(&mut device),
                    None,
                    Some(&mut d3d_ctx),
                )
                .map_err(|e| format!("D3D11CreateDevice failed: {e}"))?;
            }
        }
        let device = device.ok_or("null D3D11 device")?;
        let d3d_ctx = d3d_ctx.ok_or("null D3D11 context")?;

        let dxgi_dev: IDXGIDevice = device.cast().map_err(|e| e.to_string())?;
        let adapter: IDXGIAdapter = unsafe { dxgi_dev.GetAdapter().map_err(|e| e.to_string())? };
        let factory: IDXGIFactory2 = unsafe { adapter.GetParent().map_err(|e| e.to_string())? };

        let sd = DXGI_SWAP_CHAIN_DESC1 {
            Width: init_w.max(1),
            Height: init_h.max(1),
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            Scaling: DXGI_SCALING_STRETCH,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
            AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
            ..Default::default()
        };
        let swap = unsafe {
            factory
                .CreateSwapChainForComposition(&device, &sd, None)
                .map_err(|e| format!("CreateSwapChainForComposition failed: {e}"))?
        };
        let comp_dev: IDCompositionDevice =
            unsafe { DCompositionCreateDevice(&dxgi_dev).map_err(|e| format!("DCompositionCreateDevice: {e}"))? };
        let comp_target = unsafe {
            comp_dev
                .CreateTargetForHwnd(hwnd, true)
                .map_err(|e| format!("CreateTargetForHwnd: {e}"))?
        };
        let comp_visual = unsafe { comp_dev.CreateVisual().map_err(|e| e.to_string())? };
        unsafe {
            comp_visual.SetContent(&swap).map_err(|e| e.to_string())?;
            comp_target.SetRoot(&comp_visual).map_err(|e| e.to_string())?;
            comp_dev.Commit().map_err(|e| e.to_string())?;
        }

        let d2d_factory: ID2D1Factory1 = unsafe {
            D2D1CreateFactory(
                D2D1_FACTORY_TYPE_SINGLE_THREADED,
                Some(&D2D1_FACTORY_OPTIONS::default()),
            )
            .map_err(|e| format!("D2D1CreateFactory: {e}"))?
        };
        let d2d_device = unsafe { d2d_factory.CreateDevice(&dxgi_dev).map_err(|e| e.to_string())? };
        let d2d_ctx = unsafe {
            d2d_device
                .CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)
                .map_err(|e| e.to_string())?
        };
        unsafe {
            d2d_ctx.SetDpi(96.0, 96.0);
            d2d_ctx.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
        }

        let dwrite: IDWriteFactory = unsafe {
            DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).map_err(|e| e.to_string())?
        };
        let stroke_props = D2D1_STROKE_STYLE_PROPERTIES {
            startCap: D2D1_CAP_STYLE_ROUND,
            endCap: D2D1_CAP_STYLE_ROUND,
            lineJoin: D2D1_LINE_JOIN_ROUND,
            ..Default::default()
        };
        let round_stroke = unsafe { ID2D1Factory::CreateStrokeStyle(&d2d_factory, &stroke_props, None).ok() };

        let backdrop = BackdropPipeline::new(&device)?;
        let tilt = TiltPipeline::new(&device)?;
        let reveal = ThemeRevealPipeline::new(&device)?;

        let mut gfx = Self {
            device,
            d3d_ctx,
            swap,
            _comp_dev: comp_dev,
            _comp_target: comp_target,
            _comp_visual: comp_visual,
            d2d_factory,
            _d2d_device: d2d_device,
            d2d_ctx,
            dwrite,
            round_stroke,
            backbuffer: None,
            panel_surface: None,
            width: 0,
            height: 0,
            backdrop,
            tilt,
            reveal,
            noise_bmp: None,
            hover_light_bmp: None,
            fmt_cache: HashMap::new(),
        };
        gfx.ensure_size(init_w.max(1), init_h.max(1))?;
        Ok(gfx)
    }

    pub fn ensure_size(&mut self, w: u32, h: u32) -> Result<(), String> {
        let w = w.max(1);
        let h = h.max(1);
        if self.backbuffer.is_some() && self.width == w && self.height == h {
            return Ok(());
        }
        unsafe {
            self.d2d_ctx.SetTarget(None);
            self.d3d_ctx.OMSetRenderTargets(None, None);
        }
        self.reveal.cancel();
        self.panel_surface = None;
        self.backbuffer = None;

        if self.width != 0 && self.height != 0 && (self.width != w || self.height != h) {
            unsafe {
                self.swap
                    .ResizeBuffers(0, w, h, DXGI_FORMAT_UNKNOWN, Default::default())
                    .map_err(|e| format!("ResizeBuffers: {e}"))?;
            }
        }
        let tex: ID3D11Texture2D = unsafe {
            self.swap
                .GetBuffer(0)
                .map_err(|e| format!("GetBuffer: {e}"))?
        };
        let rtv = unsafe {
            let mut r: Option<ID3D11RenderTargetView> = None;
            self.device
                .CreateRenderTargetView(&tex, None, Some(&mut r))
                .map_err(|e| format!("Backbuffer CreateRTV: {e}"))?;
            r.ok_or("null backbuffer rtv")?
        };
        let d2d_bmp = create_d2d_target_bitmap(&self.d2d_ctx, &tex)?;
        self.backbuffer = Some(SurfaceTarget {
            tex,
            rtv,
            srv: None,
            d2d_bmp,
        });
        self.width = w;
        self.height = h;
        Ok(())
    }

    pub fn ensure_panel_surface(&mut self) -> Result<(), String> {
        if self.panel_surface.is_some() {
            return Ok(());
        }
        self.panel_surface = Some(create_bgra_surface(
            &self.device,
            &self.d2d_ctx,
            self.width,
            self.height,
        )?);
        Ok(())
    }

    pub fn noise_bitmap(&mut self) -> Option<ID2D1Bitmap1> {
        if self.noise_bmp.is_some() {
            return self.noise_bmp.clone();
        }
        const N: usize = 512;
        let mut data = vec![0u8; N * N * 4];
        for y in 0..N {
            for x in 0..N {
                let mut h = (x as u32)
                    .wrapping_mul(374_761_393)
                    .wrapping_add((y as u32).wrapping_mul(668_265_263));
                h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
                h ^= h >> 16;
                let v = (88 + (h & 0x4F)) as u8;
                let i = (y * N + x) * 4;
                data[i] = v;
                data[i + 1] = v;
                data[i + 2] = v;
                data[i + 3] = 255;
            }
        }
        let desc = D3D11_TEXTURE2D_DESC {
            Width: N as u32,
            Height: N as u32,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_R8G8B8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_IMMUTABLE,
            BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
            ..Default::default()
        };
        let init = D3D11_SUBRESOURCE_DATA {
            pSysMem: data.as_ptr() as *const c_void,
            SysMemPitch: (N * 4) as u32,
            SysMemSlicePitch: 0,
        };
        let bmp = unsafe {
            let mut tex: Option<ID3D11Texture2D> = None;
            self.device.CreateTexture2D(&desc, Some(&init), Some(&mut tex)).ok()?;
            let surf: IDXGISurface = tex?.cast().ok()?;
            let props = D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_R8G8B8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.0,
                dpiY: 96.0,
                bitmapOptions: windows::Win32::Graphics::Direct2D::D2D1_BITMAP_OPTIONS_NONE,
                colorContext: std::mem::ManuallyDrop::new(None),
            };
            self.d2d_ctx.CreateBitmapFromDxgiSurface(&surf, Some(&props)).ok()
        };
        self.noise_bmp = bmp.clone();
        bmp
    }

    pub fn hover_light_bitmap(&mut self) -> Option<ID2D1Bitmap1> {
        if self.hover_light_bmp.is_some() {
            return self.hover_light_bmp.clone();
        }
        const SIDE: usize = 64;
        let mut pixels = vec![0u8; SIDE * SIDE * 4];
        for y in 0..SIDE {
            for x in 0..SIDE {
                let dx = 2.0 * x as f32 / (SIDE - 1) as f32 - 1.0;
                let dy = 2.0 * y as f32 / (SIDE - 1) as f32 - 1.0;
                let t = (1.0 - dx * dx - dy * dy).max(0.0);
                let a = (255.0 * t * t * t) as u8;
                let i = (y * SIDE + x) * 4;
                pixels[i] = a;
                pixels[i + 1] = a;
                pixels[i + 2] = a;
                pixels[i + 3] = a;
            }
        }
        let props = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
            bitmapOptions: windows::Win32::Graphics::Direct2D::D2D1_BITMAP_OPTIONS_NONE,
            colorContext: std::mem::ManuallyDrop::new(None),
        };
        let bmp = unsafe {
            self.d2d_ctx
                .CreateBitmap(
                    D2D_SIZE_U {
                        width: SIDE as u32,
                        height: SIDE as u32,
                    },
                    Some(pixels.as_ptr() as *const c_void),
                    (SIDE * 4) as u32,
                    &props,
                )
                .ok()
        };
        self.hover_light_bmp = bmp.clone();
        bmp
    }

    /// Cached DirectWrite text format (`family_id`: 0 = YaHei UI, 1 = Georgia, 2 = Consolas).
    pub fn font(&mut self, family_id: u8, size_px: f32, bold: bool, italic: bool) -> Option<IDWriteTextFormat> {
        let size_key = (size_px.clamp(8.0, 72.0) * 2.0).round() as u16;
        let weight_key = if bold { 700u16 } else { 400u16 };
        let key = (family_id, size_key, weight_key, italic);
        if let Some(f) = self.fmt_cache.get(&key) {
            return Some(f.clone());
        }
        if self.fmt_cache.len() > 256 {
            self.fmt_cache.clear();
        }
        let family: PCWSTR = match family_id {
            1 => w!("Georgia"),
            2 => w!("Consolas"),
            _ => w!("Microsoft YaHei UI"),
        };
        let weight: DWRITE_FONT_WEIGHT = if bold {
            if family_id == 0 {
                DWRITE_FONT_WEIGHT_SEMI_BOLD
            } else {
                DWRITE_FONT_WEIGHT_BOLD
            }
        } else {
            DWRITE_FONT_WEIGHT_NORMAL
        };
        let style: DWRITE_FONT_STYLE = if italic {
            DWRITE_FONT_STYLE_ITALIC
        } else {
            DWRITE_FONT_STYLE_NORMAL
        };
        let fmt = unsafe {
            self.dwrite
                .CreateTextFormat(
                    family,
                    None,
                    weight,
                    style,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size_key as f32 * 0.5,
                    w!("zh-cn"),
                )
                .ok()?
        };
        unsafe {
            let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
        }
        self.fmt_cache.insert(key, fmt.clone());
        Some(fmt)
    }

    pub fn measure_text(&self, fmt: &IDWriteTextFormat, text: &str) -> (f32, f32) {
        if text.is_empty() {
            return (0.0, unsafe { fmt.GetFontSize() * 1.32 });
        }
        let wide: Vec<u16> = HSTRING::from(text).as_wide().to_vec();
        let Ok(layout) = (unsafe { self.dwrite.CreateTextLayout(&wide, fmt, 4096.0, 256.0) }) else {
            return (0.0, 14.0);
        };
        let mut m = DWRITE_TEXT_METRICS::default();
        if unsafe { layout.GetMetrics(&mut m) }.is_ok() {
            (m.widthIncludingTrailingWhitespace, m.height)
        } else {
            (0.0, 14.0)
        }
    }

    pub fn make_layout(&self, fmt: &IDWriteTextFormat, text: &str, max_w: f32, max_h: f32) -> Option<(IDWriteTextLayout, DWRITE_TEXT_METRICS)> {
        let wide: Vec<u16> = HSTRING::from(text).as_wide().to_vec();
        let layout = unsafe {
            self.dwrite
                .CreateTextLayout(&wide, fmt, max_w.max(8.0), max_h.max(8.0))
                .ok()?
        };
        let mut m = DWRITE_TEXT_METRICS::default();
        unsafe { layout.GetMetrics(&mut m).ok()? };
        Some((layout, m))
    }
}

/// Applies the exact rounded/projected HRGN to `hwnd` so transparent gaps pass
/// mouse clicks straight through to the desktop.
pub fn apply_window_shape(hwnd: HWND, shape: &WindowShape) -> bool {
    let region = unsafe { CreateRectRgn(0, 0, 0, 0) };
    if region.is_invalid() {
        return false;
    }
    let add = |b: &RoundedBounds| -> bool {
        if b.is_empty() {
            return true;
        }
        let part = unsafe {
            CreateRoundRectRgn(
                b.left - 2,
                b.top - 2,
                b.right + 3,
                b.bottom + 3,
                b.diameter + 4,
                b.diameter + 4,
            )
        };
        if part.is_invalid() {
            return false;
        }
        let ok = unsafe { CombineRgn(region, region, part, RGN_OR) } != Default::default();
        unsafe {
            let _ = DeleteObject(part);
        }
        ok
    };

    let mut ok = if shape.tilted() {
        let b = shape.panel;
        let w = (b.right - b.left).max(0) as f32;
        let h = (b.bottom - b.top).max(0) as f32;
        let r = (b.diameter as f32 * 0.5).min(0.5 * w.min(h));
        let centers = [
            (b.right as f32 - r, b.top as f32 + r),
            (b.right as f32 - r, b.bottom as f32 - r),
            (b.left as f32 + r, b.bottom as f32 - r),
            (b.left as f32 + r, b.top as f32 + r),
        ];
        const STEPS: usize = 24;
        let center = shape.center();
        let mut pts = Vec::with_capacity(4 * (STEPS + 1));
        for (corner, &(cx, cy)) in centers.iter().enumerate() {
            for i in 0..=STEPS {
                let angle = (corner as f32 - 1.0 + i as f32 / STEPS as f32) * (PI * 0.5);
                let p = shape.map((cx + r * angle.cos(), cy + r * angle.sin()), false);
                let dx = p.0 - center.0;
                let dy = p.1 - center.1;
                let len = dx.hypot(dy).max(1.0);
                pts.push(POINT {
                    x: (p.0 + dx / len * 2.5).round() as i32,
                    y: (p.1 + dy / len * 2.5).round() as i32,
                });
            }
        }
        let part = unsafe { CreatePolygonRgn(&pts, WINDING) };
        let res = !part.is_invalid()
            && unsafe { CombineRgn(region, region, part, RGN_OR) } != Default::default();
        if !part.is_invalid() {
            unsafe {
                let _ = DeleteObject(part);
            }
        }
        res
    } else {
        add(&shape.panel)
    };

    if ok {
        ok = add(&shape.rail);
    }
    for hint in &shape.hints {
        if ok {
            ok = add(hint);
        }
    }
    if !ok {
        unsafe {
            let _ = DeleteObject(region);
        }
        return false;
    }
    // On success, Windows owns `region` and excludes holes from hit testing.
    if unsafe { SetWindowRgn(hwnd, region, false) } == 0 {
        unsafe {
            let _ = DeleteObject(region);
        }
        return false;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hlsl_shaders_compile_cleanly() {
        assert!(compile_shader(BACKDROP_HLSL, s!("VSMain"), s!("vs_4_0")).is_ok());
        assert!(compile_shader(BACKDROP_HLSL, s!("PSWallpaper"), s!("ps_4_0")).is_ok());
        assert!(compile_shader(BACKDROP_HLSL, s!("PSDown"), s!("ps_4_0")).is_ok());
        assert!(compile_shader(BACKDROP_HLSL, s!("PSBlur"), s!("ps_4_0")).is_ok());

        assert!(compile_shader(TILT_HLSL, s!("VS"), s!("vs_4_0")).is_ok());
        assert!(compile_shader(TILT_HLSL, s!("PS"), s!("ps_4_0")).is_ok());

        assert!(compile_shader(REVEAL_HLSL, s!("VS"), s!("vs_4_0")).is_ok());
        assert!(compile_shader(REVEAL_HLSL, s!("PS"), s!("ps_4_0")).is_ok());
    }
}
