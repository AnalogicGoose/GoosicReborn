//! How a frame is cut into layers around glass the platform draws.

use gpui::{
    bounds, point, size, Background, Bounds, ContentMask, GlassParams, PaintGlass, Quad,
    ScaledPixels, Scene,
};

fn area(x: f32, y: f32, width: f32, height: f32) -> Bounds<ScaledPixels> {
    bounds(
        point(ScaledPixels(x), ScaledPixels(y)),
        size(ScaledPixels(width), ScaledPixels(height)),
    )
}

fn window() -> Bounds<ScaledPixels> {
    area(0., 0., 1000., 800.)
}

fn glass(shape: Bounds<ScaledPixels>, native: bool) -> PaintGlass {
    PaintGlass {
        order: 0,
        bounds: if native { window() } else { shape },
        content_mask: ContentMask { bounds: window() },
        shape,
        corner_radius: ScaledPixels(10.),
        params: GlassParams::default(),
        native,
    }
}

fn quad(area: Bounds<ScaledPixels>) -> Quad {
    Quad {
        bounds: area,
        content_mask: ContentMask { bounds: window() },
        background: Background::from(gpui::red()),
        ..Default::default()
    }
}

fn layers(paint: impl FnOnce(&mut Scene)) -> Vec<usize> {
    let mut scene = Scene::default();
    paint(&mut scene);
    scene.finish();
    scene.glass_layers().to_vec()
}

#[test]
fn glasses_apart_share_a_layer() {
    let layers = layers(|scene| {
        scene.insert_primitive(quad(window()));
        scene.insert_primitive(glass(area(100., 700., 800., 60.), true));
        scene.insert_primitive(quad(area(120., 710., 40., 40.)));
        scene.insert_primitive(glass(area(100., 20., 400., 40.), true));
    });
    assert_eq!(layers, [1, 1]);
}

#[test]
fn a_menu_over_the_players_buttons_has_a_layer_of_its_own() {
    let layers = layers(|scene| {
        scene.insert_primitive(quad(window()));
        scene.insert_primitive(glass(area(100., 700., 800., 60.), true));
        scene.insert_primitive(quad(area(600., 710., 40., 40.)));
        scene.insert_primitive(glass(area(580., 400., 200., 340.), true));
    });
    assert_eq!(layers, [1, 2]);
}

#[test]
fn glass_the_renderer_draws_stays_in_the_page() {
    let layers = layers(|scene| {
        scene.insert_primitive(quad(window()));
        scene.insert_primitive(glass(area(900., 100., 30., 30.), false));
        scene.insert_primitive(glass(area(100., 700., 800., 60.), true));
    });
    assert_eq!(layers, [0, 1]);
}
