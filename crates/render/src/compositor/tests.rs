//! The compositor against known colours, drawn on whatever graphics device
//! this machine has (a software one will do). Without any device there is
//! nothing to draw with: the checks say so and pass.

use super::*;

type Gpu = (wgpu::Device, wgpu::Queue);

fn gpu() -> Option<Gpu> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()));
    let Ok(adapter) = adapter else {
        eprintln!("no graphics device here: the compositor isn't checked");
        return None;
    };
    match pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())) {
        Ok(pair) => Some(pair),
        Err(err) => {
            eprintln!("the graphics device didn't open ({err}): the compositor isn't checked");
            None
        }
    }
}

/// BT.709, limited range: what most recordings are.
const TO_RGB: [[f32; 4]; 3] = {
    let (y, black, none) = (255.0 / 219.0, 16.0 / 255.0, 128.0 / 255.0);
    let (rv, gu, gv, bu) = (1.792_74, -0.213_25, -0.532_91, 2.112_40);
    [
        [y, 0.0, rv, -y * black - rv * none],
        [y, gu, gv, -y * black - (gu + gv) * none],
        [y, bu, 0.0, -y * black - bu * none],
    ]
};

const GREY: [u8; 3] = [126, 128, 128];
const WHITE: [u8; 3] = [235, 128, 128];

fn texture(
    (device, queue): &Gpu,
    (width, height): (u32, u32),
    format: wgpu::TextureFormat,
    bytes: &[u8],
) -> wgpu::TextureView {
    let size = wgpu::Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    };
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        texture.as_image_copy(),
        bytes,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(bytes.len() as u32 / height),
            rows_per_image: Some(height),
        },
        size,
    );
    texture.create_view(&wgpu::TextureViewDescriptor::default())
}

/// A picture's planes: brightness from `luma` (by position), one colour.
struct Planes {
    luma: wgpu::TextureView,
    chroma: wgpu::TextureView,
    u: wgpu::TextureView,
    v: wgpu::TextureView,
}

impl Planes {
    fn new(gpu: &Gpu, (width, height): (u32, u32), luma: impl Fn(u32, u32) -> u8, [u, v]: [u8; 2]) -> Planes {
        let bytes: Vec<u8> = (0..height)
            .flat_map(|y| (0..width).map(move |x| (x, y)))
            .map(|(x, y)| luma(x, y))
            .collect();
        let half = (width.div_ceil(2), height.div_ceil(2));
        let count = (half.0 * half.1) as usize;
        Planes {
            luma: texture(gpu, (width, height), wgpu::TextureFormat::R8Unorm, &bytes),
            chroma: texture(gpu, half, wgpu::TextureFormat::Rg8Unorm, &[u, v].repeat(count)),
            u: texture(gpu, half, wgpu::TextureFormat::R8Unorm, &vec![u; count]),
            v: texture(gpu, half, wgpu::TextureFormat::R8Unorm, &vec![v; count]),
        }
    }

    fn flat(gpu: &Gpu, size: (u32, u32), yuv: [u8; 3]) -> Planes {
        Planes::new(gpu, size, |_, _| yuv[0], [yuv[1], yuv[2]])
    }

    fn two(&self) -> Pixels<'_> {
        Pixels::TwoPlanes {
            luma: &self.luma,
            chroma: &self.chroma,
        }
    }

    fn three(&self) -> Pixels<'_> {
        Pixels::ThreePlanes {
            luma: &self.luma,
            u: &self.u,
            v: &self.v,
        }
    }
}

fn whole(pixels: Pixels<'_>, frame: (u32, u32)) -> Drawn<'_> {
    Drawn {
        pixels,
        to_rgb: TO_RGB,
        rotation: 0,
        area: Area::fitted(frame, frame),
        part: Part::WHOLE,
        opacity: 1.0,
        colour: Colour::NEUTRAL,
        blend: None,
        mode: Mode::Normal,
    }
}

/// A finished picture as rows of RGBA bytes.
struct Shown {
    width: u32,
    bytes: Vec<u8>,
}

impl Shown {
    fn at(&self, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * self.width + x) * 4) as usize;
        [
            self.bytes[i],
            self.bytes[i + 1],
            self.bytes[i + 2],
            self.bytes[i + 3],
        ]
    }
}

/// Puts `layers` together in a frame of `size`, shows it in an 8-bit target
/// of `target` format and reads that back.
fn compose(
    gpu: &Gpu,
    working: Working,
    target: wgpu::TextureFormat,
    size: (u32, u32),
    layers: &[Drawn<'_>],
) -> Shown {
    compose_with(gpu, working, target, size, layers, &[])
}

/// Like [`compose`], with `effects` applied to the frame before it is shown.
fn compose_with(
    gpu: &Gpu,
    working: Working,
    target: wgpu::TextureFormat,
    size: (u32, u32),
    layers: &[Drawn<'_>],
    effects: &[crate::Effect],
) -> Shown {
    let (device, queue) = gpu;
    let compositor = Compositor::new(device, working);
    let shower = Shower::new(device, target);
    let mut frame = compositor.frame(device, size);
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    compositor.draw(device, queue, &mut encoder, &mut frame, layers);
    if !effects.is_empty() {
        let passes = crate::Effects::new(device, working);
        let mut take = |size| compositor.frame(device, size);
        let mut done = Vec::new();
        let pictures = crate::Pictures {
            take: &mut take,
            done: &mut done,
        };
        frame = passes
            .apply(device, queue, &mut encoder, frame, effects, pictures)
            .picture;
    }
    // Shown at the size the effects left it: larger when they drew past
    // its edges.
    let size = frame.size();
    let extent = wgpu::Extent3d {
        width: size.0,
        height: size.1,
        depth_or_array_layers: 1,
    };
    let window = device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: extent,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: target,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let window_view = window.create_view(&wgpu::TextureViewDescriptor::default());
    let showing = shower.showing(device, queue, frame.view(), frame.working());
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &window_view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::GREEN),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        shower.draw(&mut pass, &showing);
    }
    // Rows in a buffer start at multiples of 256 bytes.
    let row = (size.0 * 4).div_ceil(256) * 256;
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(row * size.1),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    encoder.copy_texture_to_buffer(
        window.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row),
                rows_per_image: Some(size.1),
            },
        },
        extent,
    );
    queue.submit([encoder.finish()]);
    buffer.map_async(wgpu::MapMode::Read, .., |result| result.unwrap());
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let mapped = buffer.get_mapped_range(..).unwrap();
    Shown {
        width: size.0,
        bytes: mapped
            .chunks(row as usize)
            .flat_map(|r| r[..size.0 as usize * 4].to_vec())
            .collect(),
    }
}

const EIGHT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const BOTH: [Working; 2] = [Working::Linear, Working::Display];

fn near(got: [u8; 4], want: [u8; 3], slack: u8) -> bool {
    (0..3).all(|i| got[i].abs_diff(want[i]) <= slack)
}

#[test]
fn a_picture_that_fills_the_frame_comes_out_as_it_went_in() {
    let Some(gpu) = gpu() else { return };
    let size = (64, 36);
    let grey = Planes::flat(&gpu, size, GREY);
    for working in BOTH {
        for pixels in [grey.two(), grey.three()] {
            let shown = compose(&gpu, working, EIGHT, size, &[whole(pixels, size)]);
            // (126 - 16) / 219 of full white.
            for at in [(0, 0), (32, 18), (63, 35)] {
                let got = shown.at(at.0, at.1);
                assert!(near(got, [128; 3], 1), "{working:?} at {at:?}: {got:?}");
                assert_eq!(got[3], 255);
            }
        }
    }
}

#[test]
fn a_target_that_stores_srgb_shows_the_same_picture() {
    let Some(gpu) = gpu() else { return };
    let size = (16, 16);
    let grey = Planes::flat(&gpu, size, GREY);
    for working in BOTH {
        let shown = compose(
            &gpu,
            working,
            wgpu::TextureFormat::Rgba8UnormSrgb,
            size,
            &[whole(grey.two(), size)],
        );
        assert!(
            near(shown.at(8, 8), [128; 3], 1),
            "{working:?}: {:?}",
            shown.at(8, 8)
        );
    }
}

#[test]
fn a_wider_picture_has_black_above_and_below() {
    let Some(gpu) = gpu() else { return };
    let (frame, picture) = ((64, 64), (64, 32));
    let white = Planes::flat(&gpu, picture, WHITE);
    let layer = Drawn {
        area: Area::fitted(picture, frame),
        ..whole(white.two(), frame)
    };
    for working in BOTH {
        let shown = compose(&gpu, working, EIGHT, frame, &[layer]);
        assert!(near(shown.at(32, 32), [255; 3], 1), "{working:?} middle");
        assert!(
            near(shown.at(32, 20), [255; 3], 1),
            "{working:?} inside the top edge"
        );
        assert!(near(shown.at(32, 10), [0; 3], 0), "{working:?} above");
        assert!(near(shown.at(32, 54), [0; 3], 0), "{working:?} below");
    }
}

#[test]
fn half_strength_white_mixes_as_light_in_linear_and_as_numbers_in_display() {
    let Some(gpu) = gpu() else { return };
    let size = (16, 16);
    let (grey, white) = (Planes::flat(&gpu, size, GREY), Planes::flat(&gpu, size, WHITE));
    let layers = [
        whole(grey.two(), size),
        Drawn {
            opacity: 0.5,
            ..whole(white.two(), size)
        },
    ];
    // Halfway between 128 and 255 as numbers.
    let display = compose(&gpu, Working::Display, EIGHT, size, &layers).at(8, 8);
    assert!(near(display, [192; 3], 1), "{display:?}");
    // Halfway between their light: ((0.502^2.4 + 1) / 2)^(1/2.4) = 0.805.
    let linear = compose(&gpu, Working::Linear, EIGHT, size, &layers).at(8, 8);
    assert!(near(linear, [205; 3], 1), "{linear:?}");
}

#[test]
fn only_the_chosen_part_of_the_picture_is_shown() {
    let Some(gpu) = gpu() else { return };
    let size = (64, 32);
    // Dark on the left half, bright on the right.
    let halves = Planes::new(&gpu, size, |x, _| if x < 32 { 16 } else { 235 }, [128, 128]);
    let right = Drawn {
        part: Part {
            left: 0.5,
            top: 0.0,
            width: 0.5,
            height: 1.0,
        },
        ..whole(halves.two(), size)
    };
    let shown = compose(&gpu, Working::Linear, EIGHT, size, &[right]);
    assert!(near(shown.at(4, 16), [255; 3], 1), "{:?}", shown.at(4, 16));
    assert!(near(shown.at(60, 16), [255; 3], 1));
    let all = compose(&gpu, Working::Linear, EIGHT, size, &[whole(halves.two(), size)]);
    assert!(near(all.at(4, 16), [0; 3], 1));
    assert!(near(all.at(60, 16), [255; 3], 1));
}

#[test]
fn a_picture_stored_lying_down_is_shown_upright() {
    let Some(gpu) = gpu() else { return };
    // Stored 64 wide: dark on its left half. Shown a quarter turn clockwise,
    // the stored left edge is the top.
    let stored = Planes::new(&gpu, (64, 32), |x, _| if x < 32 { 16 } else { 235 }, [128, 128]);
    let frame = (32, 64);
    let layer = Drawn {
        rotation: 90,
        ..whole(stored.two(), frame)
    };
    let shown = compose(&gpu, Working::Display, EIGHT, frame, &[layer]);
    assert!(near(shown.at(16, 8), [0; 3], 1), "top: {:?}", shown.at(16, 8));
    assert!(
        near(shown.at(16, 56), [255; 3], 1),
        "bottom: {:?}",
        shown.at(16, 56)
    );
}

#[test]
fn a_see_through_rgba_picture_lets_the_layer_below_show() {
    let Some(gpu) = gpu() else { return };
    let size = (16, 16);
    let grey = Planes::flat(&gpu, size, GREY);
    // Solid red on the left half, nothing at all on the right.
    let bytes: Vec<u8> = (0..16 * 16)
        .flat_map(|i| {
            if i % 16 < 8 {
                [255, 0, 0, 255]
            } else {
                [0, 0, 0, 0]
            }
        })
        .collect();
    let rgba = texture(&gpu, size, EIGHT, &bytes);
    let layers = [whole(grey.two(), size), whole(Pixels::Rgba(&rgba), size)];
    for working in BOTH {
        let shown = compose(&gpu, working, EIGHT, size, &layers);
        assert!(
            near(shown.at(3, 8), [255, 0, 0], 1),
            "{working:?}: {:?}",
            shown.at(3, 8)
        );
        assert!(
            near(shown.at(12, 8), [128; 3], 1),
            "{working:?}: {:?}",
            shown.at(12, 8)
        );
    }
}

#[test]
fn a_smaller_turned_layer_sits_where_its_area_says() {
    let Some(gpu) = gpu() else { return };
    let size = (64, 64);
    let (grey, white) = (Planes::flat(&gpu, size, GREY), Planes::flat(&gpu, size, WHITE));
    // A square of 20 turned 45 degrees around the middle of the frame: its
    // corners point up, right, down and left.
    let reach = 20.0 / std::f32::consts::SQRT_2;
    let diamond = Drawn {
        area: Area {
            origin: (32.0, 32.0 - reach),
            across: (reach, reach),
            down: (-reach, reach),
        },
        ..whole(white.two(), size)
    };
    let shown = compose(
        &gpu,
        Working::Linear,
        EIGHT,
        size,
        &[whole(grey.two(), size), diamond],
    );
    assert!(near(shown.at(32, 32), [255; 3], 1), "the middle is the layer");
    assert!(near(shown.at(32, 22), [255; 3], 1), "towards its top corner too");
    assert!(
        near(shown.at(22, 22), [128; 3], 1),
        "but not where a square's corner would be"
    );
    assert!(near(shown.at(4, 4), [128; 3], 1));
}

#[test]
fn quick_colour_works_on_light_the_same_in_both_kinds_of_frame() {
    let Some(gpu) = gpu() else { return };
    let size = (16, 16);
    let grey = Planes::flat(&gpu, size, GREY);
    let with = |colour: Colour, working| {
        let layer = Drawn {
            colour,
            ..whole(grey.two(), size)
        };
        compose(&gpu, working, EIGHT, size, &[layer]).at(8, 8)
    };
    for working in BOTH {
        // A stop brighter is twice the light: (2 x 0.502^2.4)^(1/2.4) = 0.67.
        let brighter = with(Colour::from_sliders(1.0, 0.0, 0.0, 0.0, 0.0), working);
        assert!(near(brighter, [171; 3], 2), "{working:?}: {brighter:?}");
        // Warmer: more red, less blue, about as bright.
        let warm = with(Colour::from_sliders(0.0, 0.0, 0.0, 0.5, 0.0), working);
        assert!(
            warm[0] > 135 && warm[2] < 120 && warm[1].abs_diff(128) < 12,
            "{working:?}: {warm:?}"
        );
        // More magenta: less green.
        let magenta = with(Colour::from_sliders(0.0, 0.0, 0.0, 0.0, 0.5), working);
        assert!(
            magenta[1] < magenta[0] && magenta[1] < magenta[2],
            "{working:?}: {magenta:?}"
        );
        // Harder contrast pushes a value above middle grey up; no colour
        // at all leaves a grey as it is.
        let harder = with(Colour::from_sliders(0.0, 0.5, 0.0, 0.0, 0.0), working);
        assert!(harder[0] > 128 && harder[0] < 140, "{working:?}: {harder:?}");
        let no_colour = with(Colour::from_sliders(0.0, 0.0, -1.0, 0.0, 0.0), working);
        assert!(near(no_colour, [128; 3], 1), "{working:?}: {no_colour:?}");
    }
    // Without colour, red becomes the grey that is as bright: 0.2126 of the
    // light, 0.2126^(1/2.4) = 0.52 on screen.
    let red = texture(&gpu, size, EIGHT, &[255, 0, 0, 255].repeat(16 * 16));
    let layer = Drawn {
        colour: Colour::from_sliders(0.0, 0.0, -1.0, 0.0, 0.0),
        ..whole(Pixels::Rgba(&red), size)
    };
    let shown = compose(&gpu, Working::Linear, EIGHT, size, &[layer]).at(8, 8);
    assert!(near(shown, [134; 3], 2), "{shown:?}");
}

/// Puts `layers` together and reads the frame back as an encoder would get it.
fn read_back(gpu: &Gpu, working: Working, size: (u32, u32), layers: &[Drawn<'_>]) -> Vec<u8> {
    let (device, queue) = gpu;
    let compositor = Compositor::new(device, working);
    let mut frame = compositor.frame(device, size);
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    compositor.draw(device, queue, &mut encoder, &mut frame, layers);
    queue.submit([encoder.finish()]);
    let mut reader = crate::Reader::new(device, size);
    let mut out = Vec::new();
    reader
        .read(device, queue, frame.view(), working, &mut out)
        .unwrap();
    assert_eq!(out.len(), reader.bytes());
    out
}

#[test]
fn a_frame_read_back_for_an_encoder_has_the_planes_it_was_made_from() {
    let Some(gpu) = gpu() else { return };
    let size = (64, 36);
    // A saturated red in BT.709 limited range, and the usual grey.
    for yuv in [[63, 102, 240], GREY, [16, 128, 128], WHITE] {
        let picture = Planes::flat(&gpu, size, yuv);
        for working in BOTH {
            let nv12 = read_back(&gpu, working, size, &[whole(picture.two(), size)]);
            let (luma, chroma) = nv12.split_at(64 * 36);
            assert!(
                luma.iter().all(|&y| y.abs_diff(yuv[0]) <= 1),
                "{working:?} {yuv:?}: {}",
                luma[0]
            );
            assert!(
                chroma
                    .chunks(2)
                    .all(|uv| uv[0].abs_diff(yuv[1]) <= 1 && uv[1].abs_diff(yuv[2]) <= 1),
                "{working:?} {yuv:?}: {:?}",
                &chroma[..2]
            );
        }
    }
    // Reading again and again uses the same buffers.
    let grey = Planes::flat(&gpu, size, GREY);
    let (device, queue) = &gpu;
    let compositor = Compositor::new(device, Working::Linear);
    let mut frame = compositor.frame(device, size);
    let mut reader = crate::Reader::new(device, size);
    let mut out = Vec::new();
    for _ in 0..3 {
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        compositor.draw(
            device,
            queue,
            &mut encoder,
            &mut frame,
            &[whole(grey.two(), size)],
        );
        queue.submit([encoder.finish()]);
        reader
            .read(device, queue, frame.view(), Working::Linear, &mut out)
            .unwrap();
        assert_eq!(out[100], 126);
    }
}

#[test]
fn rows_come_back_without_the_padding_the_card_adds() {
    let Some(gpu) = gpu() else { return };
    // 70 wide: rows of 70 and 70 bytes, padded to 256 on the way.
    let size = (70, 10);
    let halves = Planes::new(&gpu, size, |x, _| if x < 35 { 16 } else { 235 }, [128, 128]);
    let nv12 = read_back(&gpu, Working::Display, size, &[whole(halves.two(), size)]);
    assert_eq!(nv12.len(), 70 * 10 * 3 / 2);
    for row in nv12[..700].chunks(70) {
        assert!(row[2] <= 17 && row[67] >= 234, "{} {}", row[2], row[67]);
    }
    assert_eq!(
        crate::reader::black((4, 2)),
        [16, 16, 16, 16, 16, 16, 16, 16, 128, 128, 128, 128]
    );
    assert_eq!(
        crate::Reader::new(&gpu.0, (71, 11)).size(),
        (70, 10),
        "odd sides lose a pixel"
    );
}

#[test]
fn a_reader_that_gave_up_waiting_reads_again() {
    let Some(gpu) = gpu() else { return };
    let (device, queue) = &gpu;
    let size = (64, 36);
    let grey = Planes::flat(&gpu, size, GREY);
    let compositor = Compositor::new(device, Working::Linear);
    let mut frame = compositor.frame(device, size);
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    compositor.draw(
        device,
        queue,
        &mut encoder,
        &mut frame,
        &[whole(grey.two(), size)],
    );
    queue.submit([encoder.finish()]);
    let mut reader = crate::Reader::new(device, size);
    let mut out = Vec::new();
    // No patience at all: it gives up before the card answers, and lets go
    // of both buffers, which would otherwise still be waited for and make
    // the next read a graphics error.
    let gave_up = reader.read_within(
        device,
        queue,
        frame.view(),
        Working::Linear,
        &mut out,
        std::time::Duration::ZERO,
    );
    assert_eq!(gave_up, Err(crate::ReadError::TimedOut));
    for _ in 0..2 {
        reader
            .read(device, queue, frame.view(), Working::Linear, &mut out)
            .unwrap();
        assert_eq!(out[100], 126);
    }
}

#[test]
fn a_frame_is_reused_for_the_next_picture() {
    let Some(gpu) = gpu() else { return };
    let (device, queue) = &gpu;
    let size = (16, 16);
    let grey = Planes::flat(&gpu, size, GREY);
    let compositor = Compositor::new(device, Working::Linear);
    let mut frame = compositor.frame(device, size);
    assert_eq!(frame.size(), size);
    for layers in [2, 1, 3] {
        let drawn = vec![whole(grey.two(), size); layers];
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        compositor.draw(device, queue, &mut encoder, &mut frame, &drawn);
        queue.submit([encoder.finish()]);
    }
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    assert_eq!(frame.uniforms.len(), 3, "one buffer a layer, kept");
}

#[test]
fn a_part_of_a_turned_picture_is_a_part_of_what_is_seen() {
    let Some(gpu) = gpu() else { return };
    // Stored 64 wide, brighter in three steps from left to right. Shown a
    // quarter turn clockwise, the steps run from top to bottom.
    let stored = Planes::new(
        &gpu,
        (64, 32),
        |x, _| [16, 126, 235][(x * 3 / 64) as usize],
        [128, 128],
    );
    let frame = (32, 32);
    let lower_half = Drawn {
        rotation: 90,
        part: Part {
            left: 0.0,
            top: 0.5,
            width: 1.0,
            height: 0.5,
        },
        ..whole(stored.two(), frame)
    };
    let shown = compose(&gpu, Working::Display, EIGHT, frame, &[lower_half]);
    // The lower half holds the end of the middle step and the bright one.
    assert!(near(shown.at(16, 3), [128; 3], 1), "top: {:?}", shown.at(16, 3));
    assert!(
        near(shown.at(16, 28), [255; 3], 1),
        "bottom: {:?}",
        shown.at(16, 28)
    );
    assert!(near(shown.at(2, 28), [255; 3], 1), "the same all the way across");
}

#[test]
fn two_frames_blend_as_light_mixes_in_both_working_formats() {
    let Some(gpu) = gpu() else { return };
    let size = (16, 16);
    let black = Planes::flat(&gpu, size, [16, 128, 128]);
    let white = Planes::flat(&gpu, size, WHITE);
    let blended = Drawn {
        blend: Some((white.two(), 0.5)),
        ..whole(black.two(), size)
    };
    // Half the light of white: 0.5^(1/2.4) = 0.749 of the way up.
    for working in BOTH {
        let shown = compose(&gpu, working, EIGHT, size, &[blended]).at(8, 8);
        assert!(near(shown, [191; 3], 1), "{working:?}: {shown:?}");
    }
    // A share of nothing leaves the first picture as it is.
    let none = Drawn {
        blend: Some((black.two(), 0.0)),
        ..whole(white.two(), size)
    };
    let shown = compose(&gpu, Working::Linear, EIGHT, size, &[none]).at(8, 8);
    assert!(near(shown, [255; 3], 1), "{shown:?}");
    // A second picture stored another way is left out.
    let mismatched = Drawn {
        blend: Some((white.three(), 1.0)),
        ..whole(black.two(), size)
    };
    let shown = compose(&gpu, Working::Linear, EIGHT, size, &[mismatched]).at(8, 8);
    assert!(near(shown, [0; 3], 1), "{shown:?}");
}

#[test]
fn a_picture_the_compositor_made_is_drawn_again_as_it_was_and_coloured() {
    let Some(gpu) = gpu() else { return };
    let size = (16, 16);
    let grey = Planes::flat(&gpu, size, GREY);
    for working in BOTH {
        // Grey over the left half of a see-through picture (a nested
        // timeline's, where nothing covers the right half).
        let (device, queue) = &gpu;
        let compositor = Compositor::new(device, working);
        let mut made = compositor.frame(device, size);
        let left = Drawn {
            area: Area::fitted((8, 16), (8, 16)),
            ..whole(grey.two(), size)
        };
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        compositor.draw_over(device, queue, &mut encoder, &mut made, &[left], Background::Clear);
        queue.submit([encoder.finish()]);
        let again = |colour: Colour| Drawn {
            pixels: Pixels::Made(made.view()),
            to_rgb: [[0.0; 4]; 3],
            colour,
            ..whole(grey.two(), size)
        };
        let shown = compose(&gpu, working, EIGHT, size, &[again(Colour::NEUTRAL)]);
        assert!(
            near(shown.at(4, 8), [128; 3], 1),
            "{working:?}: {:?}",
            shown.at(4, 8)
        );
        assert!(
            near(shown.at(12, 8), [0; 3], 0),
            "see-through shows black: {:?}",
            shown.at(12, 8)
        );
        // A stop brighter, worked on light as a clip's own colour is.
        let brighter = compose(
            &gpu,
            working,
            EIGHT,
            size,
            &[again(Colour::from_sliders(1.0, 0.0, 0.0, 0.0, 0.0))],
        );
        assert!(
            near(brighter.at(4, 8), [171; 3], 2),
            "{working:?}: {:?}",
            brighter.at(4, 8)
        );
    }
}

#[test]
fn a_vignette_darkens_the_edges_as_light_in_both_working_formats() {
    let Some(gpu) = gpu() else { return };
    let size = (64, 64);
    let white = Planes::flat(&gpu, size, WHITE);
    let hard = |amount| crate::Effect::Vignette {
        amount,
        size: 0.5,
        softness: 0.0,
    };
    for working in BOTH {
        let full = compose_with(
            &gpu,
            working,
            EIGHT,
            size,
            &[whole(white.two(), size)],
            &[hard(1.0)],
        );
        assert!(
            near(full.at(32, 32), [255, 255, 255], 2),
            "{working:?} middle: {:?}",
            full.at(32, 32)
        );
        assert!(
            near(full.at(0, 0), [0, 0, 0], 2),
            "{working:?} corner: {:?}",
            full.at(0, 0)
        );
        // Half the light at the corners, whatever the frame is made in.
        let half = compose_with(
            &gpu,
            working,
            EIGHT,
            size,
            &[whole(white.two(), size)],
            &[hard(0.5)],
        );
        let want = (0.5f32.powf(1.0 / 2.4) * 255.0).round() as u8;
        assert!(
            near(half.at(0, 0), [want; 3], 3),
            "{working:?}: {:?} for {want}",
            half.at(0, 0)
        );
        // Two in a row: a quarter.
        let twice = compose_with(
            &gpu,
            working,
            EIGHT,
            size,
            &[whole(white.two(), size)],
            &[hard(0.5), hard(0.5)],
        );
        let want = (0.25f32.powf(1.0 / 2.4) * 255.0).round() as u8;
        assert!(
            near(twice.at(0, 0), [want; 3], 3),
            "{working:?}: {:?} for {want}",
            twice.at(0, 0)
        );
    }
}

/// A picture of `size` from its brightness per pixel, in a frame of its size, with `effects`.
fn with_effects(
    gpu: &Gpu,
    working: Working,
    size: (u32, u32),
    luma: impl Fn(u32, u32) -> u8,
    effects: &[crate::Effect],
) -> Shown {
    let planes = Planes::new(gpu, size, luma, [128, 128]);
    compose_with(gpu, working, EIGHT, size, &[whole(planes.two(), size)], effects)
}

fn reds(shown: &Shown) -> Vec<u8> {
    shown.bytes.chunks(4).map(|p| p[0]).collect()
}

#[test]
fn grain_varies_the_picture_the_same_way_for_the_same_frame() {
    let Some(gpu) = gpu() else { return };
    let size = (64, 64);
    let grain = |seed| crate::Effect::Grain {
        amount: 0.6,
        size: 1.0,
        seed,
    };
    for working in BOTH {
        let plain = reds(&with_effects(&gpu, working, size, |_, _| GREY[0], &[]));
        let one = reds(&with_effects(&gpu, working, size, |_, _| GREY[0], &[grain(7)]));
        let again = reds(&with_effects(&gpu, working, size, |_, _| GREY[0], &[grain(7)]));
        let next = reds(&with_effects(&gpu, working, size, |_, _| GREY[0], &[grain(8)]));
        assert_eq!(one, again, "{working:?}: the same frame, the same grain");
        assert_ne!(one, next, "{working:?}: the next frame, other grain");
        let differ = one.iter().zip(&plain).filter(|(a, b)| a != b).count();
        assert!(
            differ > one.len() / 2,
            "{working:?}: most pixels change: {differ}"
        );
        let mean = |v: &[u8]| v.iter().map(|&x| f64::from(x)).sum::<f64>() / v.len() as f64;
        assert!(
            (mean(&one) - mean(&plain)).abs() < 4.0,
            "{working:?}: about as bright as before"
        );
    }
}

#[test]
fn sharpen_leaves_flat_areas_and_steepens_edges() {
    let Some(gpu) = gpu() else { return };
    let size = (64, 64);
    let sharpen = [crate::Effect::Sharpen {
        amount: 1.0,
        radius: 20.0,
    }];
    // Dark left half, light right half.
    let step = |x: u32, _| if x < 32 { 70 } else { 180 };
    let plain = with_effects(&gpu, Working::Linear, size, step, &[]);
    let sharp = with_effects(&gpu, Working::Linear, size, step, &sharpen);
    assert!(
        near(sharp.at(8, 32), [plain.at(8, 32)[0]; 3], 2),
        "flat stays: {:?}",
        sharp.at(8, 32)
    );
    assert!(
        sharp.at(31, 32)[0] < plain.at(31, 32)[0],
        "darker beside the edge"
    );
    assert!(
        sharp.at(32, 32)[0] > plain.at(32, 32)[0],
        "lighter beside the edge"
    );
}

#[test]
fn glow_spreads_light_around_bright_parts_only() {
    let Some(gpu) = gpu() else { return };
    let size = (64, 64);
    let glow = [crate::Effect::Glow {
        amount: 1.0,
        threshold: 0.5,
        radius: 200.0,
    }];
    // A white square in the middle of dark grey.
    let square = |x: u32, y: u32| {
        if (28..36).contains(&x) && (28..36).contains(&y) {
            235
        } else {
            40
        }
    };
    let plain = with_effects(&gpu, Working::Linear, size, square, &[]);
    let lit = with_effects(&gpu, Working::Linear, size, square, &glow);
    assert!(
        lit.at(24, 32)[0] > plain.at(24, 32)[0] + 5,
        "light beside it: {:?}",
        lit.at(24, 32)
    );
    assert!(
        lit.at(1, 1)[0] <= plain.at(1, 1)[0] + 2,
        "little in the far corner: {:?}",
        lit.at(1, 1)
    );
    // Nothing over the threshold: nothing glows.
    let dull = with_effects(&gpu, Working::Linear, size, |_, _| 40, &glow);
    assert_eq!(
        reds(&dull),
        reds(&with_effects(&gpu, Working::Linear, size, |_, _| 40, &[]))
    );
}

const LEFT_HALF: crate::Spot = crate::Spot {
    left: 0.0,
    top: 0.0,
    right: 0.5,
    bottom: 1.0,
};

#[test]
fn blur_smooths_inside_its_box_and_leaves_the_rest() {
    let Some(gpu) = gpu() else { return };
    let size = (64, 64);
    // Stripes two pixels wide.
    let stripes = |x: u32, _| if (x / 2).is_multiple_of(2) { 40 } else { 200 };
    let blur = [crate::Effect::Blur {
        radius: 100.0,
        spot: LEFT_HALF,
    }];
    for working in BOTH {
        let plain = with_effects(&gpu, working, size, stripes, &[]);
        let soft = with_effects(&gpu, working, size, stripes, &blur);
        let spread = |shown: &Shown, xs: std::ops::Range<u32>| {
            let row: Vec<u8> = xs.map(|x| shown.at(x, 32)[0]).collect();
            row.iter().max().unwrap() - row.iter().min().unwrap()
        };
        assert!(
            spread(&soft, 8..24) < spread(&plain, 8..24) / 4,
            "{working:?}: smoothed inside"
        );
        for x in 40..64 {
            assert_eq!(
                soft.at(x, 32),
                plain.at(x, 32),
                "{working:?}: untouched outside at {x}"
            );
        }
    }
}

#[test]
fn pixelate_makes_blocks_inside_its_box_only() {
    let Some(gpu) = gpu() else { return };
    let size = (64, 64);
    let ramp = |x: u32, y: u32| (16 + x * 2 + y) as u8;
    let blocks = [crate::Effect::Pixelate {
        // 16 pixels of a 64-line picture.
        size: 16.0 * 1080.0 / 64.0,
        spot: LEFT_HALF,
    }];
    let plain = with_effects(&gpu, Working::Linear, size, ramp, &[]);
    let pixel = with_effects(&gpu, Working::Linear, size, ramp, &blocks);
    // One block: the same colour across it (away from the box's edge).
    let first = pixel.at(2, 2);
    for (x, y) in [(5, 5), (10, 3), (13, 13)] {
        assert_eq!(pixel.at(x, y), first, "one block at {x},{y}");
    }
    assert_ne!(pixel.at(20, 2), first, "the next block differs");
    for x in 40..64 {
        assert_eq!(pixel.at(x, 20), plain.at(x, 20), "untouched outside at {x}");
    }
}

#[test]
fn a_move_enlarges_about_its_point_and_shifts_inside_the_frame() {
    let Some(gpu) = gpu() else { return };
    let size = (64, 64);
    // Dark left half, light right half.
    let step = |x: u32, _| if x < 32 { 40 } else { 200 };
    let moved = |scale, fixed, shift| {
        with_effects(
            &gpu,
            Working::Linear,
            size,
            step,
            &[crate::Effect::Move {
                scale,
                fixed,
                turn: 0.0,
                shift,
            }],
        )
    };
    let plain = with_effects(&gpu, Working::Linear, size, step, &[]);
    let (dark, light) = (plain.at(8, 32), plain.at(56, 32));
    // Twice as large about the left edge's middle: the dark half fills the
    // frame; about the right edge's, the light half does.
    let zoomed = moved(2.0, (0.0, 0.5), (0.0, 0.0));
    assert_eq!(zoomed.at(40, 32), dark, "dark further across");
    assert_eq!(zoomed.at(56, 32), dark);
    let other_way = moved(2.0, (1.0, 0.5), (0.0, 0.0));
    assert_eq!(other_way.at(8, 32), light);
    // Shifted half a picture: the light half on the left, nothing on the right.
    let shifted = moved(1.0, (0.5, 0.5), (0.5, 0.0));
    assert_eq!(shifted.at(8, 32), light);
    assert!(
        near(shifted.at(56, 32), [0, 0, 0], 1),
        "see-through past its edge"
    );
}

#[test]
fn a_mirror_turns_the_picture_over() {
    let Some(gpu) = gpu() else { return };
    let size = (64, 64);
    // Dark left half, light right half, darker towards the bottom.
    let step = |x: u32, y: u32| if x < 32 { 40 + y as u8 } else { 160 + y as u8 };
    let mirror = |across, down| {
        with_effects(
            &gpu,
            Working::Linear,
            size,
            step,
            &[crate::Effect::Mirror { across, down }],
        )
    };
    let plain = with_effects(&gpu, Working::Linear, size, step, &[]);
    let across = mirror(true, false);
    assert_eq!(across.at(8, 10), plain.at(55, 10), "left for right");
    assert_eq!(across.at(55, 10), plain.at(8, 10));
    let down = mirror(false, true);
    assert_eq!(down.at(8, 2), plain.at(8, 61), "top for bottom");
    let both = mirror(true, true);
    assert_eq!(both.at(8, 2), plain.at(55, 61));
    assert_eq!(reds(&mirror(false, false)), reds(&plain));
}

#[test]
fn rounded_corners_make_the_corners_see_through() {
    let Some(gpu) = gpu() else { return };
    let size = (64, 64);
    let plain = with_effects(&gpu, Working::Linear, size, |_, _| 200, &[]);
    // Fully round: a square becomes a circle.
    let round = with_effects(
        &gpu,
        Working::Linear,
        size,
        |_, _| 200,
        &[crate::Effect::Corners { radius: 1.0 }],
    );
    for (x, y) in [(1, 1), (62, 1), (1, 62), (62, 62), (6, 6)] {
        assert!(near(round.at(x, y), [0, 0, 0], 1), "see-through at {x},{y}");
    }
    for (x, y) in [(32, 32), (32, 2), (2, 32), (20, 20)] {
        assert_eq!(round.at(x, y), plain.at(x, y), "kept at {x},{y}");
    }
    let square = with_effects(
        &gpu,
        Working::Linear,
        size,
        |_, _| 200,
        &[crate::Effect::Corners { radius: 0.0 }],
    );
    assert_eq!(reds(&square), reds(&plain), "nothing rounded");
    assert!(crate::Effect::Corners { radius: 0.5 }.leaves_holes());
}

#[test]
fn an_outline_goes_round_the_picture_outside_it() {
    let Some(gpu) = gpu() else { return };
    let size = (64, 64);
    let reference = 1080.0 / 64.0;
    let plain = with_effects(&gpu, Working::Linear, size, |_, _| 120, &[]);
    for working in BOTH {
        let lined = with_effects(
            &gpu,
            working,
            size,
            |_, _| 120,
            &[crate::Effect::Outline {
                width: 4.0 * reference,
                colour: [1.0, 0.0, 0.0],
            }],
        );
        // Room for it on every side: (4 + 2 reference pixels) rounded up.
        let room = 5;
        assert_eq!(lined.width, 64 + 2 * room, "{working:?}: room was made");
        assert_eq!(
            lined.at(32 + room, 32 + room),
            plain.at(32, 32),
            "{working:?}: the picture is untouched"
        );
        assert!(
            near(lined.at(room - 2, 32 + room), [255, 0, 0], 2),
            "{working:?}: red beside it: {:?}",
            lined.at(room - 2, 32 + room)
        );
        assert!(
            near(lined.at(0, 0), [0, 0, 0], 1) || lined.at(0, 0)[0] < 255,
            "{working:?}: the corner is past its reach or rounded"
        );
    }
}

#[test]
fn a_drop_shadow_falls_behind_the_picture() {
    let Some(gpu) = gpu() else { return };
    let size = (64, 64);
    let reference = 1080.0 / 64.0;
    let plain = with_effects(&gpu, Working::Linear, size, |_, _| 120, &[]);
    // A white shadow (to see it on black), eight pixels to the right.
    let shadowed = with_effects(
        &gpu,
        Working::Linear,
        size,
        |_, _| 120,
        &[crate::Effect::Shadow {
            amount: 1.0,
            softness: 0.0,
            offset: (8.0 * reference, 0.0),
            colour: [1.0, 1.0, 1.0],
        }],
    );
    // (8 + 2 reference pixels) of room, rounded up.
    let room = 9;
    assert_eq!(shadowed.width, 64 + 2 * room);
    assert_eq!(shadowed.at(32 + room, 32 + room), plain.at(32, 32), "in front");
    assert!(
        near(shadowed.at(64 + room + 4, 32 + room), [255, 255, 255], 2),
        "the shadow past its right edge: {:?}",
        shadowed.at(64 + room + 4, 32 + room)
    );
    assert!(
        near(shadowed.at(room - 3, 32 + room), [0, 0, 0], 1),
        "nothing on the other side"
    );
    // Half as dark: half the colour.
    let faint = with_effects(
        &gpu,
        Working::Linear,
        size,
        |_, _| 120,
        &[crate::Effect::Shadow {
            amount: 0.5,
            softness: 0.0,
            offset: (8.0 * reference, 0.0),
            colour: [1.0, 1.0, 1.0],
        }],
    );
    let half = faint.at(64 + room + 4, 32 + room)[0];
    assert!((150..250).contains(&half), "about half the light: {half}");
}

/// A colour as shown (8-bit red, green, blue) as BT.709 limited-range
/// brightness and colour planes' values.
fn yuv_of([r, g, b]: [u8; 3]) -> [u8; 3] {
    let [r, g, b] = [r, g, b].map(|v| f32::from(v) / 255.0);
    let y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    let u = (b - y) / 1.8556;
    let v = (r - y) / 1.5748;
    [
        (16.0 + 219.0 * y).round() as u8,
        (128.0 + 224.0 * u).round() as u8,
        (128.0 + 224.0 * v).round() as u8,
    ]
}

/// A flat picture of `rgb` with `effects`, shown.
fn flat_with(gpu: &Gpu, rgb: [u8; 3], effects: &[crate::Effect]) -> Shown {
    let size = (16, 16);
    let planes = Planes::flat(gpu, size, yuv_of(rgb));
    compose_with(
        gpu,
        Working::Linear,
        EIGHT,
        size,
        &[whole(planes.two(), size)],
        effects,
    )
}

#[test]
fn a_chroma_key_takes_the_screen_away_and_its_spill_off_the_rest() {
    let Some(gpu) = gpu() else { return };
    let screen = [40, 180, 70];
    let key = |spill| crate::Effect::Key {
        tolerance: 0.4,
        softness: 0.3,
        spill,
        colour: screen.map(|v| f32::from(v) / 255.0),
    };
    // The screen, and a darker shade of it: gone.
    for green in [screen, [25, 110, 45]] {
        let shown = flat_with(&gpu, green, &[key(0.5)]);
        assert!(
            near(shown.at(8, 8), [0, 0, 0], 2),
            "{green:?} gone: {:?}",
            shown.at(8, 8)
        );
    }
    // A face and a red shirt stay as they were.
    for kept in [[200, 150, 120], [180, 40, 40], [128, 128, 128]] {
        let plain = flat_with(&gpu, kept, &[]);
        let shown = flat_with(&gpu, kept, &[key(0.5)]);
        let was = plain.at(8, 8);
        assert!(
            near(shown.at(8, 8), [was[0], was[1], was[2]], 3),
            "{kept:?} kept: {:?} against {:?}",
            shown.at(8, 8),
            plain.at(8, 8)
        );
    }
    // A grey with green spilled on it stays, greyer with the spill taken off.
    let spilled = [120, 150, 120];
    let left = flat_with(&gpu, spilled, &[key(0.0)]).at(8, 8);
    let cleaned = flat_with(&gpu, spilled, &[key(1.0)]).at(8, 8);
    assert!(left[1] > left[0] + 15, "still green without: {left:?}");
    assert!(cleaned[1].abs_diff(cleaned[0]) <= 4, "grey with: {cleaned:?}");
    assert!(key(0.5).leaves_holes());
}

#[test]
fn a_letterbox_puts_black_bars_round_its_shape() {
    let Some(gpu) = gpu() else { return };
    let size = (64, 64);
    let boxed = |ratio| {
        with_effects(
            &gpu,
            Working::Linear,
            size,
            |_, _| 200,
            &[crate::Effect::Letterbox { ratio }],
        )
    };
    let plain = with_effects(&gpu, Working::Linear, size, |_, _| 200, &[]);
    // Twice as wide as tall: 16 lines above and below.
    let wide = boxed(2.0);
    assert!(near(wide.at(32, 4), [0, 0, 0], 1), "a bar above");
    assert!(near(wide.at(32, 60), [0, 0, 0], 1), "a bar below");
    assert_eq!(wide.at(32, 32), plain.at(32, 32));
    assert_eq!(wide.at(2, 20), plain.at(2, 20), "nothing at the sides");
    // Half as wide as tall: bars at the sides.
    let tall = boxed(0.5);
    assert!(near(tall.at(4, 32), [0, 0, 0], 1), "a bar at the left");
    assert_eq!(tall.at(32, 2), plain.at(32, 2));
}

#[test]
fn colour_looks_change_colour_and_keep_brightness() {
    let Some(gpu) = gpu() else { return };
    let red = [200, 40, 40];
    let at = |rgb, effects: &[crate::Effect]| flat_with(&gpu, rgb, effects).at(8, 8);
    // Black and white: grey; nothing at amount 0.
    let grey = at(red, &[crate::Effect::Mono { amount: 1.0 }]);
    assert!(
        grey[0].abs_diff(grey[1]) <= 2 && grey[1].abs_diff(grey[2]) <= 2,
        "{grey:?}"
    );
    assert_eq!(at(red, &[crate::Effect::Mono { amount: 0.0 }]), at(red, &[]));
    // Sepia: warm, red over green over blue.
    let brown = at([128, 128, 128], &[crate::Effect::Sepia { amount: 1.0 }]);
    assert!(brown[0] > brown[1] && brown[1] > brown[2], "{brown:?}");
    // Duotone: black takes the shadows' colour, white the highlights'
    // (within a little: a graphics card may read white a hair under full).
    let two = |rgb| {
        at(
            rgb,
            &[crate::Effect::Duotone {
                amount: 1.0,
                shadows: [0.0, 0.0, 1.0],
                highlights: [1.0, 1.0, 0.0],
            }],
        )
    };
    assert!(near(two([0, 0, 0]), [0, 0, 255], 10), "{:?}", two([0, 0, 0]));
    assert!(
        near(two([255, 255, 255]), [255, 255, 0], 10),
        "{:?}",
        two([255, 255, 255])
    );
    // Invert: the negative as shown.
    let negative = at(red, &[crate::Effect::Invert { amount: 1.0 }]);
    let plain = at(red, &[]);
    for i in 0..3 {
        assert!(
            (255 - plain[i]).abs_diff(negative[i]) <= 3,
            "{negative:?} against {plain:?}"
        );
    }
}

#[test]
fn chromatic_aberration_moves_red_and_blue_apart() {
    let Some(gpu) = gpu() else { return };
    let size = (64, 64);
    // Dark left half, light right half.
    let step = |x: u32, _| if x < 32 { 40 } else { 200 };
    let reference = 1080.0 / 64.0;
    let split = with_effects(
        &gpu,
        Working::Linear,
        size,
        step,
        &[crate::Effect::Split {
            offset: (4.0 * reference, 0.0),
        }],
    );
    let plain = with_effects(&gpu, Working::Linear, size, step, &[]);
    // Just right of the edge: red still comes from the dark half, blue
    // from the light.
    let edge = split.at(33, 32);
    assert!(edge[0] + 50 < edge[2], "{edge:?}");
    // Far from the edge: as it was.
    assert_eq!(split.at(10, 32), plain.at(10, 32));
    assert_eq!(split.at(54, 32), plain.at(54, 32));
}

#[test]
fn a_directional_blur_smears_one_way_only() {
    let Some(gpu) = gpu() else { return };
    let size = (64, 64);
    // A light cross on dark: a column and a row through the middle.
    let cross = |x: u32, y: u32| if x == 32 || y == 32 { 220 } else { 30 };
    let plain = with_effects(&gpu, Working::Linear, size, cross, &[]);
    let across = with_effects(
        &gpu,
        Working::Linear,
        size,
        cross,
        &[crate::Effect::Smear {
            length: 16.0 * 1080.0 / 64.0,
            angle: 0.0,
        }],
    );
    // The column spreads sideways; the row stays as sharp up and down.
    assert!(
        across.at(36, 10)[0] > plain.at(36, 10)[0] + 5,
        "the column spread: {:?}",
        across.at(36, 10)
    );
    assert!(across.at(32, 10)[0] < plain.at(32, 10)[0], "and dimmed");
    assert!(
        near(across.at(10, 36), [plain.at(10, 36)[0]; 3], 2),
        "nothing above or below the row"
    );
}

#[test]
fn motion_blur_smears_along_the_movement_only() {
    let Some(gpu) = gpu() else { return };
    let size = (64, 64);
    let cross = |x: u32, y: u32| if x == 32 || y == 32 { 220 } else { 30 };
    let plain = with_effects(&gpu, Working::Linear, size, cross, &[]);
    // Still: nothing changes.
    let still = with_effects(
        &gpu,
        Working::Linear,
        size,
        cross,
        &[crate::Effect::Motion {
            back: crate::Effect::STILL,
        }],
    );
    assert!(near(still.at(32, 10), [plain.at(32, 10)[0]; 3], 2));
    assert!(near(still.at(10, 10), [plain.at(10, 10)[0]; 3], 2));
    // Moved a quarter of the width to the right while the shutter was
    // open: what is here was a quarter to the left, so the column spreads
    // to its right, not its left, and the row keeps sharp up and down.
    let moved = with_effects(
        &gpu,
        Working::Linear,
        size,
        cross,
        &[crate::Effect::Motion {
            back: [1.0, 0.0, 0.0, 1.0, -0.25, 0.0],
        }],
    );
    assert!(
        moved.at(40, 10)[0] > plain.at(40, 10)[0] + 5,
        "{:?}",
        moved.at(40, 10)
    );
    assert!(
        near(moved.at(24, 10), [plain.at(24, 10)[0]; 3], 2),
        "nothing to its left"
    );
    assert!(
        near(moved.at(56, 36), [plain.at(56, 36)[0]; 3], 2),
        "nothing above or below the row"
    );
    assert!(
        near(moved.at(56, 32), [plain.at(56, 32)[0]; 3], 2),
        "and the row as it was"
    );
    // Its left edge smears into what is outside the picture: see-through
    // a little there, so the black below shows.
    assert!(
        moved.at(1, 10)[0] + 5 < plain.at(1, 10)[0],
        "{:?}",
        moved.at(1, 10)
    );
}

#[test]
fn a_radial_blur_keeps_its_point_and_smears_towards_it() {
    let Some(gpu) = gpu() else { return };
    let size = (64, 64);
    let stripes = |x: u32, _| if (x / 4).is_multiple_of(2) { 40 } else { 200 };
    let plain = with_effects(&gpu, Working::Linear, size, stripes, &[]);
    let zoomed = with_effects(
        &gpu,
        Working::Linear,
        size,
        stripes,
        &[crate::Effect::Radial {
            amount: 0.5,
            centre: (0.5, 0.5),
        }],
    );
    let spread = |shown: &Shown, xs: std::ops::Range<u32>| {
        let row: Vec<u8> = xs.map(|x| shown.at(x, 32)[0]).collect();
        row.iter().max().unwrap() - row.iter().min().unwrap()
    };
    assert!(
        spread(&zoomed, 0..16) < spread(&plain, 0..16) / 2,
        "smeared far from it"
    );
    // Beside the point (in the middle of a stripe) the smear is too short
    // to reach the next stripe.
    assert!(
        near(zoomed.at(34, 32), [plain.at(34, 32)[0]; 3], 3),
        "next to its point, as it was: {:?}",
        zoomed.at(34, 32)
    );
}

#[test]
fn a_glitch_is_the_same_for_the_same_frame_and_off_at_nothing() {
    let Some(gpu) = gpu() else { return };
    let size = (64, 64);
    let ramp = |x: u32, y: u32| (16 + x * 3 + y) as u8;
    let glitch = |amount, seed| crate::Effect::Glitch {
        amount,
        often: 1.0,
        seed,
    };
    let plain = reds(&with_effects(&gpu, Working::Linear, size, ramp, &[]));
    let once = reds(&with_effects(
        &gpu,
        Working::Linear,
        size,
        ramp,
        &[glitch(1.0, 5)],
    ));
    let again = reds(&with_effects(
        &gpu,
        Working::Linear,
        size,
        ramp,
        &[glitch(1.0, 5)],
    ));
    assert_eq!(once, again, "the same frame, the same tears");
    let torn = (0..40).any(|seed| {
        reds(&with_effects(
            &gpu,
            Working::Linear,
            size,
            ramp,
            &[glitch(1.0, seed)],
        )) != plain
    });
    assert!(torn, "some frames are torn");
    let none = reds(&with_effects(
        &gpu,
        Working::Linear,
        size,
        ramp,
        &[glitch(0.0, 5)],
    ));
    assert_eq!(none, plain, "no amount, no glitch");
}

#[test]
fn a_lens_bulges_or_pinches_and_keeps_its_corners() {
    let Some(gpu) = gpu() else { return };
    let size = (64, 64);
    let ramp = |x: u32, y: u32| (16 + x * 3 + y / 4) as u8;
    let plain = with_effects(&gpu, Working::Linear, size, ramp, &[]);
    let lens = |bend| with_effects(&gpu, Working::Linear, size, ramp, &[crate::Effect::Lens { bend }]);
    let bulge = lens(1.0);
    // The middle magnified: a pixel right of it shows what was nearer it.
    assert!(
        bulge.at(44, 32)[0] < plain.at(44, 32)[0],
        "{:?}",
        bulge.at(44, 32)
    );
    assert!(
        near(bulge.at(0, 0), [plain.at(0, 0)[0]; 3], 4),
        "the corner stays: {:?} {:?}",
        bulge.at(0, 0),
        plain.at(0, 0)
    );
    let pinch = lens(-1.0);
    assert!(
        pinch.at(44, 32)[0] > plain.at(44, 32)[0],
        "{:?}",
        pinch.at(44, 32)
    );
    assert!(near(pinch.at(63, 32), [0, 0, 0], 1), "see-through past its edge");
    assert_eq!(reds(&lens(0.0)), reds(&plain), "straight");
    assert!(crate::Effect::Lens { bend: -0.5 }.leaves_holes());
    assert!(!crate::Effect::Lens { bend: 0.5 }.leaves_holes());
}

#[test]
fn a_mosaic_repeats_the_picture_smaller() {
    let Some(gpu) = gpu() else { return };
    let size = (64, 64);
    let ramp = |x: u32, _| (16 + x * 3) as u8;
    let plain = with_effects(&gpu, Working::Linear, size, ramp, &[]);
    let tiled = with_effects(
        &gpu,
        Working::Linear,
        size,
        ramp,
        &[crate::Effect::Tile { across: 2.0 }],
    );
    // Each half is the whole picture at half the size.
    assert!(
        near(tiled.at(8, 10), [plain.at(17, 10)[0]; 3], 3),
        "{:?}",
        tiled.at(8, 10)
    );
    assert_eq!(tiled.at(8, 10), tiled.at(40, 42), "the same in each tile");
}

#[test]
fn a_kaleidoscope_mirrors_round_the_middle() {
    let Some(gpu) = gpu() else { return };
    let size = (64, 64);
    let ramp = |x: u32, y: u32| (16 + x * 2 + y) as u8;
    let folded = with_effects(
        &gpu,
        Working::Linear,
        size,
        ramp,
        &[crate::Effect::Kaleidoscope {
            wedges: 4.0,
            turn: 0.0,
        }],
    );
    // Four wedges: the quarters mirror each other across both middles.
    for (x, y) in [(40, 36), (50, 45), (36, 52)] {
        let a = folded.at(x, y);
        let b = folded.at(63 - x, y);
        let c = folded.at(x, 63 - y);
        assert!(
            near(a, [b[0]; 3], 3) && near(a, [c[0]; 3], 3),
            "{a:?} {b:?} {c:?} at {x},{y}"
        );
    }
}

#[test]
fn posterise_leaves_few_shades() {
    let Some(gpu) = gpu() else { return };
    let size = (64, 8);
    let ramp = |x: u32, _| (16 + x * 3) as u8;
    let flat = with_effects(
        &gpu,
        Working::Linear,
        size,
        ramp,
        &[crate::Effect::Posterise { shades: 4.0 }],
    );
    let mut seen: Vec<u8> = (0..64).map(|x| flat.at(x, 4)[0]).collect();
    seen.dedup();
    assert!(seen.len() <= 4, "four shades at most: {seen:?}");
    assert!(seen.len() >= 3, "but more than one: {seen:?}");
}

#[test]
fn halftone_makes_bigger_dots_where_it_is_brighter() {
    let Some(gpu) = gpu() else { return };
    let size = (64, 64);
    let dots = |luma| {
        let shown = with_effects(
            &gpu,
            Working::Linear,
            size,
            |_, _| luma,
            &[crate::Effect::Halftone {
                size: 8.0 * 1080.0 / 64.0,
                amount: 1.0,
            }],
        );
        shown.bytes.chunks(4).filter(|p| p[0] > 30).count()
    };
    let (bright, dark) = (dots(130), dots(60));
    assert!(bright > dark, "brighter, more covered: {bright} against {dark}");
    assert!(bright < 64 * 64 * 9 / 10, "black between the dots: {bright}");
}

#[test]
fn scanlines_darken_lines_and_leave_the_ones_between() {
    let Some(gpu) = gpu() else { return };
    let size = (16, 64);
    let plain = with_effects(&gpu, Working::Linear, size, |_, _| 200, &[]);
    let lined = with_effects(
        &gpu,
        Working::Linear,
        size,
        |_, _| 200,
        &[crate::Effect::Scanlines {
            amount: 1.0,
            size: 8.0 * 1080.0 / 64.0,
        }],
    );
    let column: Vec<u8> = (0..64).map(|y| lined.at(8, y)[0]).collect();
    let darkest = *column.iter().min().unwrap();
    let lightest = *column.iter().max().unwrap();
    assert!(darkest < 70, "dark lines: {column:?}");
    assert!(lightest + 3 >= plain.at(8, 4)[0], "light between: {column:?}");
}

#[test]
fn light_leaks_and_flares_add_light_where_they_are() {
    let Some(gpu) = gpu() else { return };
    let size = (64, 36);
    let plain = with_effects(&gpu, Working::Linear, size, |_, _| 60, &[]);
    let leak = with_effects(
        &gpu,
        Working::Linear,
        size,
        |_, _| 60,
        &[crate::Effect::Leak {
            amount: 1.0,
            colour: [1.0, 0.3, 0.05],
            phase: 0.5,
        }],
    );
    let top = leak.at(32, 1);
    assert!(top[0] > plain.at(32, 1)[0] + 40, "warm light at the top: {top:?}");
    assert!(top[0] > top[2] + 30, "in its colour: {top:?}");
    let flare = with_effects(
        &gpu,
        Working::Linear,
        size,
        |_, _| 60,
        &[crate::Effect::Flare {
            amount: 1.0,
            at: (0.25, 0.25),
        }],
    );
    assert!(
        flare.at(16, 9)[0] > 240,
        "bright at its point: {:?}",
        flare.at(16, 9)
    );
    assert!(flare.at(60, 33)[0] < flare.at(16, 9)[0], "less far from it");
}

#[test]
fn speed_lines_streak_in_from_the_edges_and_leave_the_middle() {
    let Some(gpu) = gpu() else { return };
    let size = (64, 64);
    let plain = with_effects(&gpu, Working::Linear, size, |_, _| 60, &[]);
    let lines = |seed| {
        with_effects(
            &gpu,
            Working::Linear,
            size,
            |_, _| 60,
            &[crate::Effect::Speed {
                amount: 1.0,
                at: (0.5, 0.5),
                seed,
            }],
        )
    };
    let once = lines(3);
    assert_eq!(once.at(32, 32), plain.at(32, 32), "the middle stays");
    let edge: Vec<u8> = (0..64).map(|x| once.at(x, 0)[0]).collect();
    assert!(edge.iter().any(|&v| v > 200), "white at the edge: {edge:?}");
    assert!(edge.iter().any(|&v| v < 100), "not everywhere: {edge:?}");
    assert_ne!(reds(&once), reds(&lines(4)), "new every frame");
    assert_eq!(reds(&once), reds(&lines(3)), "the same for the same frame");
}

#[test]
fn an_impact_frame_is_stark_black_and_white() {
    let Some(gpu) = gpu() else { return };
    let size = (64, 8);
    let ramp = |x: u32, _| (16 + x * 3) as u8;
    let impact = |invert| {
        with_effects(
            &gpu,
            Working::Linear,
            size,
            ramp,
            &[crate::Effect::Impact {
                threshold: 0.5,
                invert,
            }],
        )
    };
    let straight = impact(false);
    assert!(near(straight.at(2, 4), [0, 0, 0], 1) && near(straight.at(61, 4), [255, 255, 255], 1));
    let swapped = impact(true);
    assert!(near(swapped.at(2, 4), [255, 255, 255], 1) && near(swapped.at(61, 4), [0, 0, 0], 1));
}

#[test]
fn a_reveal_shows_the_brightest_parts_first() {
    let Some(gpu) = gpu() else { return };
    let size = (64, 8);
    let ramp = |x: u32, _| (16 + x * 3) as u8;
    let plain = with_effects(&gpu, Working::Linear, size, ramp, &[]);
    let reveal = |done| {
        with_effects(
            &gpu,
            Working::Linear,
            size,
            ramp,
            &[crate::Effect::Reveal { done, softness: 0.1 }],
        )
    };
    let half = reveal(0.5);
    assert_eq!(half.at(62, 4), plain.at(62, 4), "the bright end is in");
    assert!(near(half.at(2, 4), [0, 0, 0], 1), "the dark end not yet");
    assert!(near(reveal(0.0).at(62, 4), [0, 0, 0], 1), "nothing at the start");
    assert_eq!(reds(&reveal(1.0)), reds(&plain), "all of it at the end");
}

#[test]
fn blend_modes_mix_with_what_is_below_as_light() {
    let Some(gpu) = gpu() else { return };
    let size = (16, 16);
    let grey = Planes::flat(&gpu, size, GREY);
    // Middle grey, as light: what the reference display's curve makes of it.
    let light = |v: f32| v.powf(2.4);
    let shown = |l: f32| (l.min(1.0).powf(1.0 / 2.4) * 255.0).round() as u8;
    let g = light((f32::from(GREY[0]) - 16.0) / 219.0);
    for (mode, want) in [
        (Mode::Normal, g),
        (Mode::Add, g + g),
        (Mode::Screen, g + g - g * g),
        (Mode::Multiply, g * g),
        (Mode::Lighten, g),
    ] {
        let top = Drawn {
            mode,
            ..whole(grey.two(), size)
        };
        let out = compose(
            &gpu,
            Working::Linear,
            EIGHT,
            size,
            &[whole(grey.two(), size), top],
        );
        let want = shown(want);
        assert!(
            near(out.at(8, 8), [want; 3], 2),
            "{mode:?}: {:?} for {want}",
            out.at(8, 8)
        );
    }
    // Half see-through: half way to the mix.
    let top = Drawn {
        mode: Mode::Multiply,
        opacity: 0.5,
        ..whole(grey.two(), size)
    };
    let out = compose(
        &gpu,
        Working::Linear,
        EIGHT,
        size,
        &[whole(grey.two(), size), top],
    );
    let want = shown(g * (0.5 * g + 0.5));
    assert!(
        near(out.at(8, 8), [want; 3], 2),
        "half multiply: {:?} for {want}",
        out.at(8, 8)
    );
}

#[test]
fn a_flash_washes_the_picture_with_its_colour() {
    let Some(gpu) = gpu() else { return };
    let size = (16, 8);
    let wash = |amount| {
        with_effects(
            &gpu,
            Working::Linear,
            size,
            |_, _| 60,
            &[crate::Effect::Wash {
                amount,
                colour: [1.0, 0.0, 0.0],
            }],
        )
    };
    let plain = with_effects(&gpu, Working::Linear, size, |_, _| 60, &[]);
    assert_eq!(wash(0.0).at(8, 4), plain.at(8, 4), "none leaves it");
    assert!(
        near(wash(1.0).at(8, 4), [255, 0, 0], 1),
        "all of it is the colour"
    );
    let half = wash(0.5).at(8, 4);
    assert!(
        half[0] > plain.at(8, 4)[0] && half[1] < plain.at(8, 4)[1],
        "{half:?}"
    );
}

#[test]
fn a_rewind_jitters_lines_and_stamps_its_corner() {
    let Some(gpu) = gpu() else { return };
    let size = (192, 108);
    let stripes = |x: u32, _| if (x / 4).is_multiple_of(2) { 200 } else { 40 };
    let rewind = |stamp, seed| {
        with_effects(
            &gpu,
            Working::Linear,
            size,
            stripes,
            &[crate::Effect::Rewind {
                amount: 1.0,
                stamp,
                roll: 0.5,
                seed,
            }],
        )
    };
    let plain = with_effects(&gpu, Working::Linear, size, stripes, &[]);
    let once = rewind(false, 3);
    assert_ne!(reds(&once), reds(&plain), "the lines move");
    assert_eq!(
        reds(&once),
        reds(&rewind(false, 3)),
        "the same for the same frame"
    );
    assert_ne!(reds(&once), reds(&rewind(false, 4)), "new every frame");
    // The ◀◀: white near the top left, away from the stripes' own white.
    let stamped = rewind(true, 3);
    let corner: Vec<[u8; 4]> = (5..16)
        .flat_map(|x| (7..11).map(move |y| (x, y)))
        .map(|(x, y)| stamped.at(x, y))
        .collect();
    assert!(corner.iter().any(|c| near(*c, [255, 255, 255], 2)), "{corner:?}");
}

#[test]
fn a_shape_shows_the_picture_inside_it_as_it_grows() {
    let Some(gpu) = gpu() else { return };
    let size = (64, 36);
    let shaped = |shape, done| {
        with_effects(
            &gpu,
            Working::Linear,
            size,
            |_, _| 200,
            &[crate::Effect::Shape { shape, done }],
        )
    };
    let plain = with_effects(&gpu, Working::Linear, size, |_, _| 200, &[]);
    for shape in 0..7 {
        let none = shaped(shape, 0.0);
        assert!(near(none.at(32, 18), [0, 0, 0], 1), "{shape}: nothing yet");
        let all = shaped(shape, 1.0);
        assert_eq!(all.at(1, 1), plain.at(1, 1), "{shape}: all of it by the end");
    }
    // An iris a third grown: the middle shows, the corners don't yet.
    let iris = shaped(0, 0.3);
    assert_eq!(iris.at(32, 18), plain.at(32, 18));
    assert!(near(iris.at(1, 1), [0, 0, 0], 1), "{:?}", iris.at(1, 1));
    // A clock hand a quarter round: the top right shows, the top left not.
    let clock = shaped(1, 0.3);
    assert_eq!(clock.at(48, 6), plain.at(48, 6));
    assert!(near(clock.at(16, 6), [0, 0, 0], 1));
    // Doors half open: the middle shows, the edges don't.
    let doors = shaped(3, 0.5);
    assert_eq!(doors.at(32, 30), plain.at(32, 30));
    assert!(near(doors.at(2, 18), [0, 0, 0], 1));
}

#[test]
fn old_film_tape_and_crt_change_the_picture_and_old_film_and_tape_each_frame() {
    let Some(gpu) = gpu() else { return };
    let size = (96, 54);
    let bars = |x: u32, _| (40 + x * 2) as u8;
    let plain = with_effects(&gpu, Working::Linear, size, bars, &[]);
    let with = |effect| with_effects(&gpu, Working::Linear, size, bars, &[effect]);
    let film = |seed| crate::Effect::OldFilm {
        amount: 1.0,
        wear: 1.0,
        flicker: 1.0,
        seed,
    };
    let tape = |seed| crate::Effect::Tape {
        amount: 1.0,
        bleed: 1.0,
        seed,
    };
    for (one, two) in [(film(3), film(4)), (tape(3), tape(4))] {
        let first = with(one);
        assert_ne!(reds(&first), reds(&plain), "{one:?} changes it");
        assert_eq!(
            reds(&first),
            reds(&with(one)),
            "{one:?}: the same frame the same way"
        );
        assert_ne!(reds(&first), reds(&with(two)), "{one:?}: new each frame");
    }
    let crt = with(crate::Effect::Crt {
        amount: 1.0,
        curve: 1.0,
        roll: 0.0,
    });
    assert!(
        near(crt.at(0, 0), [0, 0, 0], 1),
        "a dark corner past the glass: {:?}",
        crt.at(0, 0)
    );
    let middle: Vec<u8> = (0..12).map(|y| crt.at(48, 21 + y)[1]).collect();
    assert!(middle.iter().max() > middle.iter().min(), "scanlines: {middle:?}");
}

#[test]
fn stylise_and_colour_looks_change_the_picture_as_they_say() {
    let Some(gpu) = gpu() else { return };
    let size = (64, 36);
    // Dark on the left half, bright on the right: one hard edge.
    let halves = |x: u32, _| if x < 32 { 40 } else { 200 };
    let with = |effect| with_effects(&gpu, Working::Linear, size, halves, &[effect]);
    let cartoon = with(crate::Effect::Cartoon {
        amount: 1.0,
        ink: 0.3,
    });
    assert!(
        cartoon.at(32, 18)[0] < 30,
        "ink on the edge: {:?}",
        cartoon.at(32, 18)
    );
    assert!(
        cartoon.at(56, 18)[0] > 150,
        "flat colour away from it: {:?}",
        cartoon.at(56, 18)
    );
    let neon = with(crate::Effect::Neon {
        amount: 1.0,
        width: 0.3,
    });
    assert!(
        near(neon.at(8, 18), [0, 0, 0], 2),
        "black where it is flat: {:?}",
        neon.at(8, 18)
    );
    assert!(
        neon.at(32, 18)[0] > 100,
        "glowing on the edge: {:?}",
        neon.at(32, 18)
    );
    let thermal = with(crate::Effect::Heat {
        amount: 1.0,
        night: false,
        seed: 0,
    });
    assert!(
        thermal.at(8, 18)[2] > thermal.at(8, 18)[0],
        "dark is cold: {:?}",
        thermal.at(8, 18)
    );
    assert!(
        thermal.at(56, 18)[0] > thermal.at(56, 18)[2],
        "bright is hot: {:?}",
        thermal.at(56, 18)
    );
    let night = with(crate::Effect::Heat {
        amount: 1.0,
        night: true,
        seed: 0,
    });
    let green = night.at(48, 18);
    assert!(green[1] > green[0] && green[1] > green[2], "green: {green:?}");
    let map = with(crate::Effect::Gradient {
        amount: 1.0,
        shadows: [0.0, 0.0, 1.0],
        middle: [0.0, 1.0, 0.0],
        highlights: [1.0, 0.0, 0.0],
    });
    assert!(
        map.at(8, 18)[2] > map.at(8, 18)[0],
        "shadows blue: {:?}",
        map.at(8, 18)
    );
    assert!(
        map.at(56, 18)[0] > map.at(56, 18)[2],
        "highlights red: {:?}",
        map.at(56, 18)
    );
    // Colour pop on a red picture: kept when red is asked for, grey else.
    let red = Planes::new(&gpu, size, |_, _| 81, [90, 240]);
    let popped = |hue| {
        compose_with(
            &gpu,
            Working::Linear,
            EIGHT,
            size,
            &[whole(red.two(), size)],
            &[crate::Effect::Pop {
                amount: 1.0,
                hue,
                width: 0.08,
            }],
        )
    };
    let kept = popped(0.0).at(32, 18);
    assert!(kept[0] > kept[1] + 60, "red kept: {kept:?}");
    let grey = popped(0.33).at(32, 18);
    assert!(grey[0].abs_diff(grey[1]) < 6, "grey when green is kept: {grey:?}");
}

#[test]
fn a_turned_picture_narrows_in_perspective_and_a_squashed_one_stretches() {
    let Some(gpu) = gpu() else { return };
    let size = (64, 36);
    let plain = with_effects(&gpu, Working::Linear, size, |_, _| 200, &[]);
    let turned = |degrees: f32| {
        with_effects(
            &gpu,
            Working::Linear,
            size,
            |_, _| 200,
            &[crate::Effect::Turn {
                angle: degrees.to_radians(),
                pivot: 0.5,
                shade: 0.0,
            }],
        )
    };
    let flat = turned(0.0);
    assert_eq!(flat.at(2, 18), plain.at(2, 18), "unturned, as it was");
    let half = turned(60.0);
    assert_eq!(half.at(32, 18), plain.at(32, 18), "the middle stays");
    assert!(
        near(half.at(2, 18), [0, 0, 0], 1),
        "its sides come in: {:?}",
        half.at(2, 18)
    );
    let edge_on = turned(89.9);
    assert!(near(edge_on.at(20, 18), [0, 0, 0], 1), "edge on, nearly nothing");
    // Stretched twice across: the left quarter is what was half way to the middle.
    let ramp = |x: u32, _| (40 + x * 3) as u8;
    let flat = with_effects(&gpu, Working::Linear, size, ramp, &[]);
    let stretched = with_effects(
        &gpu,
        Working::Linear,
        size,
        ramp,
        &[crate::Effect::Squash { x: 2.0, y: 1.0 }],
    );
    let (a, b) = (stretched.at(16, 18)[0], flat.at(24, 18)[0]);
    assert!(a.abs_diff(b) <= 3, "{a} against {b}");
    let shrunk = with_effects(
        &gpu,
        Working::Linear,
        size,
        ramp,
        &[crate::Effect::Squash { x: 0.5, y: 1.0 }],
    );
    assert!(near(shrunk.at(2, 18), [0, 0, 0], 1), "what it leaves is empty");
}

#[test]
fn particles_move_with_time_and_light_comes_in_where_it_says() {
    let Some(gpu) = gpu() else { return };
    let size = (96, 54);
    let dark = |_: u32, _: u32| 30;
    let plain = with_effects(&gpu, Working::Linear, size, dark, &[]);
    for style in 0..6 {
        let at = |time| {
            with_effects(
                &gpu,
                Working::Linear,
                size,
                dark,
                &[crate::Effect::Particles {
                    style,
                    amount: 1.0,
                    speed: 1.0,
                    time,
                }],
            )
        };
        let now = at(1.0);
        assert_ne!(reds(&now), reds(&plain), "style {style} shows");
        assert_ne!(reds(&now), reds(&at(1.5)), "style {style} moves");
        assert_eq!(
            reds(&now),
            reds(&at(1.0)),
            "style {style}: the same moment the same way"
        );
    }
    let none = with_effects(
        &gpu,
        Working::Linear,
        size,
        dark,
        &[crate::Effect::Particles {
            style: 0,
            amount: 0.0,
            speed: 1.0,
            time: 1.0,
        }],
    );
    assert_eq!(reds(&none), reds(&plain), "none at none");
    // Rays from a bright patch reach out from it; a dark picture has none.
    let patch = |x: u32, y: u32| {
        if (40..56).contains(&x) && (4..14).contains(&y) {
            255
        } else {
            20
        }
    };
    let lit = with_effects(
        &gpu,
        Working::Linear,
        size,
        patch,
        &[crate::Effect::Rays {
            amount: 1.0,
            at: (0.5, 0.15),
        }],
    );
    let bare = with_effects(&gpu, Working::Linear, size, patch, &[]);
    assert!(lit.at(48, 30)[0] > bare.at(48, 30)[0] + 5, "{:?}", lit.at(48, 30));
    let dull = with_effects(
        &gpu,
        Working::Linear,
        size,
        dark,
        &[crate::Effect::Rays {
            amount: 1.0,
            at: (0.5, 0.15),
        }],
    );
    assert_eq!(reds(&dull), reds(&plain));
    let dirt = with_effects(
        &gpu,
        Working::Linear,
        size,
        |_, _| 200,
        &[crate::Effect::Dirt { amount: 1.0 }],
    );
    let clean = with_effects(&gpu, Working::Linear, size, |_, _| 200, &[]);
    assert_ne!(reds(&dirt), reds(&clean), "smudges show on a bright picture");
}

#[test]
fn callouts_draw_on_and_a_bar_and_a_timer_show_where_they_say() {
    let Some(gpu) = gpu() else { return };
    let size = (128, 72);
    let grey = |_: u32, _: u32| 80;
    let plain = with_effects(&gpu, Working::Linear, size, grey, &[]);
    let red = [1.0, 0.0, 0.0];
    let ring = |drawn| {
        with_effects(
            &gpu,
            Working::Linear,
            size,
            grey,
            &[crate::Effect::Callout {
                shape: 0,
                at: (0.5, 0.5),
                size: 0.5,
                drawn,
                colour: red,
            }],
        )
    };
    let reddish = |c: [u8; 4]| c[0] > 200 && c[1] < 60;
    // A ring of radius a quarter of the height: 18 pixels round the middle.
    let whole = ring(1.0);
    assert!(reddish(whole.at(64, 18)), "top: {:?}", whole.at(64, 18));
    assert!(reddish(whole.at(64 - 18, 36)), "left: {:?}", whole.at(46, 36));
    assert_eq!(whole.at(64, 36), plain.at(64, 36), "inside left alone");
    // A quarter drawn: from the top round to the right only.
    let quarter = ring(0.3);
    assert!(reddish(quarter.at(64 + 18, 36)));
    assert!(!reddish(quarter.at(64 - 18, 36)), "the left not yet");
    assert_eq!(reds(&ring(0.0)), reds(&plain), "nothing drawn at first");
    let bar = with_effects(
        &gpu,
        Working::Linear,
        size,
        grey,
        &[crate::Effect::Progress {
            done: 0.5,
            top: false,
            colour: red,
        }],
    );
    assert!(
        reddish(bar.at(30, 71)) && !reddish(bar.at(100, 71)),
        "half filled"
    );
    assert_eq!(bar.at(64, 36), plain.at(64, 36), "the rest left alone");
    let timer = with_effects(
        &gpu,
        Working::Linear,
        size,
        grey,
        &[crate::Effect::Timer {
            seconds: 88.0,
            at: (0.5, 0.5),
            size: 0.3,
            colour: red,
        }],
    );
    let lit = (0..128)
        .flat_map(|x| (20..52).map(move |y| (x, y)))
        .filter(|(x, y)| reddish(timer.at(*x, *y)))
        .count();
    assert!(lit > 40, "its digits are lit: {lit}");
    assert_eq!(timer.at(2, 2), plain.at(2, 2), "away from it, as it was");
}

#[test]
fn warps_push_the_picture_about_and_keep_its_edges() {
    let Some(gpu) = gpu() else { return };
    let size = (96, 54);
    // Stripes down, so a push across shows.
    let stripes = |x: u32, _: u32| if (x / 6).is_multiple_of(2) { 230 } else { 90 };
    let plain = with_effects(&gpu, Working::Linear, size, stripes, &[]);
    let warp = |style, amount, time| {
        with_effects(
            &gpu,
            Working::Linear,
            size,
            stripes,
            &[crate::Effect::Warp {
                style,
                amount,
                size: 0.5,
                speed: 1.0,
                at: (0.5, 0.5),
                time,
            }],
        )
    };
    for style in 0..7 {
        let now = warp(style, 1.0, 1.0);
        assert_ne!(reds(&now), reds(&plain), "style {style} moves the picture");
        assert_eq!(
            reds(&now),
            reds(&warp(style, 1.0, 1.0)),
            "style {style}: the same each time"
        );
        assert_eq!(
            reds(&warp(style, 0.0, 1.0)),
            reds(&plain),
            "style {style}: none at none"
        );
        for (x, y) in [(0, 0), (95, 0), (0, 53), (95, 53)] {
            // Every stripe is grey or brighter: black would be a hole.
            assert!(
                now.at(x, y)[0] >= 40,
                "style {style}: nothing see-through at {x}, {y}"
            );
        }
    }
    // Waves, ripples, haze and drift move with time; a swirl and a bulge
    // stay as they are.
    for style in [0, 1, 4, 6] {
        assert_ne!(
            reds(&warp(style, 1.0, 1.0)),
            reds(&warp(style, 1.0, 1.4)),
            "style {style} moves"
        );
    }
    assert_eq!(reds(&warp(2, 1.0, 1.0)), reds(&warp(2, 1.0, 3.0)));
    // A swirl one way is not the swirl the other.
    assert_ne!(reds(&warp(2, 1.0, 0.0)), reds(&warp(2, -1.0, 0.0)));
}

#[test]
fn a_masked_effect_changes_only_inside_its_mask() {
    let Some(gpu) = gpu() else { return };
    let size = (96, 54);
    let dark = |_: u32, _: u32| 40;
    let plain = with_effects(&gpu, Working::Linear, size, dark, &[]);
    let inverted = with_effects(
        &gpu,
        Working::Linear,
        size,
        dark,
        &[crate::Effect::Invert { amount: 1.0 }],
    );
    // A sharp rectangle over the left half.
    let left_half = |invert: f32| crate::Effect::MaskEnd {
        mask: [[0.25, 0.5, 0.5, 1.0], [0.0, 0.0001, invert, 2.0]],
    };
    let masked = |end| {
        with_effects(
            &gpu,
            Working::Linear,
            size,
            dark,
            &[
                crate::Effect::MaskStart,
                crate::Effect::Invert { amount: 1.0 },
                end,
            ],
        )
    };
    let inside = masked(left_half(0.0));
    assert!(near(
        inside.at(10, 27),
        inverted.at(10, 27)[..3].try_into().unwrap(),
        2
    ));
    assert!(near(
        inside.at(85, 27),
        plain.at(85, 27)[..3].try_into().unwrap(),
        2
    ));
    let outside = masked(left_half(1.0));
    assert!(near(
        outside.at(10, 27),
        plain.at(10, 27)[..3].try_into().unwrap(),
        2
    ));
    assert!(near(
        outside.at(85, 27),
        inverted.at(85, 27)[..3].try_into().unwrap(),
        2
    ));
    // A mask's end without its start, or a start alone, changes nothing.
    let alone = with_effects(&gpu, Working::Linear, size, dark, &[left_half(0.0)]);
    assert_eq!(reds(&alone), reds(&plain));
    let started = with_effects(
        &gpu,
        Working::Linear,
        size,
        dark,
        &[crate::Effect::MaskStart, crate::Effect::Invert { amount: 1.0 }],
    );
    assert_eq!(reds(&started), reds(&inverted));
}
