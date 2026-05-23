#![deny(unsafe_code)]

mod document;
mod fixtures;
mod fountain;
mod layout;

use std::{path::PathBuf, time::Instant};

use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::input::mouse::{MouseScrollUnit, MouseWheel};
use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use document::{BlockKind, Document, TextPosition};
use fixtures::{ScriptLibrary, fallback_document};
use layout::{LayoutCache, layout_document};

const WINDOW_WIDTH: u32 = 1280;
const WINDOW_HEIGHT: u32 = 820;
const VIEWPORT_LEFT_X: f32 = -560.0;
const VIEWPORT_TOP_Y: f32 = 230.0;
const VIEWPORT_HEIGHT: f32 = 540.0;
const LINE_POOL_SIZE: usize = 72;
const OVERSCAN_LINES: usize = 8;
const CARET_WIDTH: f32 = 2.0;
const CARET_CHAR_WIDTH: f32 = 9.6;
const SELECTION_POOL_SIZE: usize = LINE_POOL_SIZE;

#[derive(Resource, Debug, Clone)]
struct FixturePaths {
    screenplays_dir: PathBuf,
}

impl Default for FixturePaths {
    fn default() -> Self {
        let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        Self {
            screenplays_dir: manifest_dir.join("../../screenplays/real-movies"),
        }
    }
}

#[derive(Component)]
struct MetricsText;

#[derive(Component)]
struct SourceHeaderText;

#[derive(Component)]
struct DocumentLineSlot {
    slot: usize,
}

#[derive(Component)]
struct CaretMarker;

#[derive(Component)]
struct SelectionMarkerSlot {
    slot: usize,
}

#[derive(Resource)]
struct LoadedDocument {
    document: Document,
}

#[derive(Resource)]
struct ScriptLibraryState {
    library: ScriptLibrary,
}

#[derive(Resource)]
struct CurrentScript {
    index: usize,
}

#[derive(Resource)]
struct LayoutResource {
    cache: LayoutCache,
    layout_ms: f64,
}

#[derive(Resource)]
struct ViewportState {
    scroll_y: f32,
    height: f32,
}

impl ViewportState {
    fn scroll_by(&mut self, delta_y: f32, total_height: f32) {
        let max_scroll = (total_height - self.height).max(0.0);
        self.scroll_y = (self.scroll_y + delta_y).clamp(0.0, max_scroll);
    }
}

#[derive(Resource)]
struct EditorState {
    caret: TextPosition,
    selection_anchor: Option<TextPosition>,
    selection_focus: Option<TextPosition>,
    dragging_selection: bool,
    layout_dirty: bool,
}

impl EditorState {
    fn clear_selection(&mut self) {
        self.selection_anchor = None;
        self.selection_focus = None;
        self.dragging_selection = false;
    }

    fn normalized_selection(&self) -> Option<(TextPosition, TextPosition)> {
        let anchor = self.selection_anchor?;
        let focus = self.selection_focus?;
        if anchor == focus {
            return None;
        }
        Some(if anchor <= focus {
            (anchor, focus)
        } else {
            (focus, anchor)
        })
    }
}

#[derive(Resource, Default)]
struct RenderMetrics {
    visible_lines: usize,
    total_lines: usize,
    total_blocks: usize,
    entity_count: usize,
    layout_ms: f64,
    render_update_ms: f64,
}

fn main() {
    App::new()
        .insert_resource(ClearColor(Color::srgb(0.095, 0.1, 0.105)))
        .insert_resource(FixturePaths::default())
        .add_plugins(DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                title: "Eidetic Bevy Text Editor Experiment".to_string(),
                resolution: (WINDOW_WIDTH, WINDOW_HEIGHT).into(),
                ..default()
            }),
            ..default()
        }))
        .add_systems(Startup, setup)
        .add_systems(
            Update,
            (
                handle_scroll,
                handle_script_switch,
                handle_pointer_click,
                handle_keyboard_input,
                refresh_layout_if_dirty,
                update_rendered_lines,
                update_selection_markers,
                update_caret_marker,
                update_metrics,
            )
                .chain(),
        )
        .run();
}

fn setup(mut commands: Commands, fixture_paths: Res<FixturePaths>) {
    commands.spawn(Camera2d);
    let script_library = ScriptLibrary::discover(fixture_paths.screenplays_dir.clone());
    let document = script_library.load(0).unwrap_or_else(fallback_document);
    let layout_started = Instant::now();
    let layout_cache = layout_document(&document);
    let layout_ms = layout_started.elapsed().as_secs_f64() * 1000.0;
    let total_blocks = document.block_count();
    let total_lines = layout_cache.lines.len();
    let initial_caret = document.first_editable_position().unwrap_or(TextPosition {
        block_index: 0,
        char_index: 0,
    });

    commands.spawn((
        Text2d::new("Eidetic Bevy Text Editor Experiment"),
        TextFont::from_font_size(30.0),
        TextColor(Color::srgb(0.92, 0.92, 0.88)),
        bevy::sprite::Anchor::TOP_LEFT,
        Transform::from_xyz(-590.0, 360.0, 0.0),
    ));

    commands.spawn((
        Text2d::new(source_header_text(
            &document,
            &layout_cache,
            &script_library,
            0,
            &fixture_paths,
        )),
        TextFont::from_font_size(17.0),
        TextColor(Color::srgb(0.68, 0.72, 0.76)),
        bevy::sprite::Anchor::TOP_LEFT,
        TextLayout::new_with_justify(Justify::Left),
        SourceHeaderText,
        Transform::from_xyz(-590.0, 315.0, 0.0),
    ));

    spawn_line_pool(&mut commands);
    spawn_selection_pool(&mut commands);
    spawn_caret(&mut commands);

    commands.spawn((
        Text2d::new("metrics pending"),
        TextFont::from_font_size(15.0),
        TextColor(Color::srgb(0.56, 0.88, 0.72)),
        bevy::sprite::Anchor::TOP_LEFT,
        MetricsText,
        Transform::from_xyz(-590.0, -330.0, 0.0),
    ));

    commands.insert_resource(LoadedDocument { document });
    commands.insert_resource(ScriptLibraryState {
        library: script_library,
    });
    commands.insert_resource(CurrentScript { index: 0 });
    commands.insert_resource(LayoutResource {
        cache: layout_cache,
        layout_ms,
    });
    commands.insert_resource(ViewportState {
        scroll_y: 0.0,
        height: VIEWPORT_HEIGHT,
    });
    commands.insert_resource(EditorState {
        caret: initial_caret,
        selection_anchor: None,
        selection_focus: None,
        dragging_selection: false,
        layout_dirty: false,
    });
    commands.insert_resource(RenderMetrics {
        total_blocks,
        total_lines,
        layout_ms,
        ..default()
    });
}

fn spawn_line_pool(commands: &mut Commands) {
    for slot in 0..LINE_POOL_SIZE {
        commands.spawn((
            Text2d::new(""),
            TextFont::from_font_size(16.0),
            TextColor(Color::srgb(0.82, 0.84, 0.82)),
            bevy::sprite::Anchor::TOP_LEFT,
            TextLayout::new_with_justify(Justify::Left),
            Visibility::Hidden,
            DocumentLineSlot { slot },
            Transform::from_xyz(VIEWPORT_LEFT_X, VIEWPORT_TOP_Y, 0.0),
        ));
    }
}

fn spawn_caret(commands: &mut Commands) {
    commands.spawn((
        Sprite::from_color(Color::srgb(0.58, 0.95, 0.76), Vec2::new(CARET_WIDTH, 18.0)),
        CaretMarker,
        Visibility::Hidden,
        Transform::from_xyz(VIEWPORT_LEFT_X, VIEWPORT_TOP_Y, 2.0),
    ));
}

fn spawn_selection_pool(commands: &mut Commands) {
    for slot in 0..SELECTION_POOL_SIZE {
        commands.spawn((
            Sprite::from_color(Color::srgba(0.2, 0.45, 0.8, 0.35), Vec2::new(1.0, 18.0)),
            SelectionMarkerSlot { slot },
            Visibility::Hidden,
            Transform::from_xyz(VIEWPORT_LEFT_X, VIEWPORT_TOP_Y, -1.0),
        ));
    }
}

fn source_header_text(
    document: &Document,
    layout: &LayoutCache,
    library: &ScriptLibrary,
    index: usize,
    fixture_paths: &FixturePaths,
) -> String {
    format!(
        "Source {} of {}: {}\nBlocks: {} | laid-out lines: {}\nFixture directory:\n{}",
        index + 1,
        library.len().max(1),
        document.source_name,
        document.block_count(),
        layout.lines.len(),
        fixture_paths.screenplays_dir.display()
    )
}

fn font_size_for_kind(kind: BlockKind) -> f32 {
    match kind {
        BlockKind::SceneHeading | BlockKind::Character | BlockKind::Transition => 16.5,
        _ => 16.0,
    }
}

fn color_for_kind(kind: BlockKind) -> TextColor {
    let color = match kind {
        BlockKind::SceneHeading => Color::srgb(0.95, 0.93, 0.78),
        BlockKind::Character => Color::srgb(0.78, 0.9, 0.95),
        BlockKind::Dialogue | BlockKind::Parenthetical => Color::srgb(0.9, 0.9, 0.86),
        BlockKind::Transition => Color::srgb(0.92, 0.74, 0.62),
        _ => Color::srgb(0.82, 0.84, 0.82),
    };
    TextColor(color)
}

fn handle_pointer_click(
    mouse_buttons: Res<ButtonInput<MouseButton>>,
    window: Single<&Window, With<PrimaryWindow>>,
    layout: Res<LayoutResource>,
    viewport: Res<ViewportState>,
    mut editor: ResMut<EditorState>,
) {
    if mouse_buttons.just_pressed(MouseButton::Left) {
        let Some(position) = pointer_text_position(&window, &layout.cache, &viewport) else {
            return;
        };
        editor.caret = position;
        editor.selection_anchor = Some(position);
        editor.selection_focus = Some(position);
        editor.dragging_selection = true;
    }

    if mouse_buttons.pressed(MouseButton::Left)
        && editor.dragging_selection
        && let Some(position) = pointer_text_position(&window, &layout.cache, &viewport)
    {
        editor.caret = position;
        editor.selection_focus = Some(position);
    }

    if mouse_buttons.just_released(MouseButton::Left) {
        editor.dragging_selection = false;
        if editor.normalized_selection().is_none() {
            editor.clear_selection();
        }
    }
}

fn pointer_text_position(
    window: &Window,
    layout: &LayoutCache,
    viewport: &ViewportState,
) -> Option<TextPosition> {
    let cursor_position = window.cursor_position()?;
    let world_x = cursor_position.x - (window.width() * 0.5);
    let world_y = (window.height() * 0.5) - cursor_position.y;
    hit_test_text_position(layout, viewport, world_x, world_y)
}

fn handle_script_switch(
    keyboard: Res<ButtonInput<KeyCode>>,
    library: Res<ScriptLibraryState>,
    mut current: ResMut<CurrentScript>,
    mut document: ResMut<LoadedDocument>,
    mut layout: ResMut<LayoutResource>,
    mut viewport: ResMut<ViewportState>,
    mut editor: ResMut<EditorState>,
    mut metrics: ResMut<RenderMetrics>,
    header: Single<&mut Text2d, With<SourceHeaderText>>,
    fixture_paths: Res<FixturePaths>,
) {
    let library = &library.library;
    let Some(next_index) = requested_script_index(&keyboard, current.index, library.len()) else {
        return;
    };
    let Some(next_document) = library.load(next_index) else {
        return;
    };

    let started = Instant::now();
    let next_layout = layout_document(&next_document);
    let layout_ms = started.elapsed().as_secs_f64() * 1000.0;
    let initial_caret = next_document
        .first_editable_position()
        .unwrap_or(TextPosition {
            block_index: 0,
            char_index: 0,
        });

    current.index = next_index;
    viewport.scroll_y = 0.0;
    editor.caret = initial_caret;
    editor.layout_dirty = false;
    let mut header = header.into_inner();
    header.0 = source_header_text(
        &next_document,
        &next_layout,
        &library,
        next_index,
        &fixture_paths,
    );
    document.document = next_document;
    layout.cache = next_layout;
    layout.layout_ms = layout_ms;
    metrics.total_blocks = document.document.block_count();
    metrics.total_lines = layout.cache.lines.len();
    metrics.layout_ms = layout_ms;
}

fn requested_script_index(
    keyboard: &ButtonInput<KeyCode>,
    current_index: usize,
    script_count: usize,
) -> Option<usize> {
    if script_count == 0 {
        return None;
    }

    if keyboard.just_pressed(KeyCode::Tab) {
        return Some((current_index + 1) % script_count);
    }

    [
        KeyCode::F1,
        KeyCode::F2,
        KeyCode::F3,
        KeyCode::F4,
        KeyCode::F5,
        KeyCode::F6,
        KeyCode::F7,
        KeyCode::F8,
        KeyCode::F9,
    ]
    .into_iter()
    .position(|key| keyboard.just_pressed(key))
    .filter(|index| *index < script_count)
}

fn hit_test_text_position(
    layout: &LayoutCache,
    viewport: &ViewportState,
    world_x: f32,
    world_y: f32,
) -> Option<TextPosition> {
    let document_y = viewport.scroll_y + (VIEWPORT_TOP_Y - world_y);
    let line = layout
        .lines
        .iter()
        .find(|line| document_y >= line.y && document_y <= line.y + line.line_height)?;

    let local_x = (world_x - (VIEWPORT_LEFT_X + line.x)).max(0.0);
    let column = (local_x / CARET_CHAR_WIDTH).round().max(0.0) as usize;

    Some(TextPosition {
        block_index: line.block_index,
        char_index: (line.char_start + column).min(line.char_end),
    })
}

fn handle_keyboard_input(
    mut keyboard_input_reader: MessageReader<KeyboardInput>,
    keyboard: Res<ButtonInput<KeyCode>>,
    mut document: ResMut<LoadedDocument>,
    mut editor: ResMut<EditorState>,
) {
    for keyboard_input in keyboard_input_reader.read() {
        if !keyboard_input.state.is_pressed() {
            continue;
        }

        match (&keyboard_input.logical_key, &keyboard_input.text) {
            (Key::ArrowLeft, _) => {
                move_caret_with_optional_selection(
                    &document.document,
                    &mut editor,
                    keyboard.pressed(KeyCode::ShiftLeft) || keyboard.pressed(KeyCode::ShiftRight),
                    false,
                );
            }
            (Key::ArrowRight, _) => {
                move_caret_with_optional_selection(
                    &document.document,
                    &mut editor,
                    keyboard.pressed(KeyCode::ShiftLeft) || keyboard.pressed(KeyCode::ShiftRight),
                    true,
                );
            }
            (Key::Home, _) | (Key::End, _) | (Key::PageDown, _) | (Key::PageUp, _) => {}
            (Key::Backspace, _) => {
                editor.clear_selection();
                editor.caret = document.document.delete_backward(editor.caret);
                editor.layout_dirty = true;
            }
            (Key::Delete, _) => {
                editor.clear_selection();
                editor.caret = document.document.delete_forward(editor.caret);
                editor.layout_dirty = true;
            }
            (Key::Enter, _) => {
                editor.clear_selection();
                editor.caret = document.document.split_block(editor.caret);
                editor.layout_dirty = true;
            }
            (_, Some(inserted_text)) if inserted_text.chars().all(is_printable_char) => {
                editor.clear_selection();
                editor.caret = document.document.insert_text(editor.caret, inserted_text);
                editor.layout_dirty = true;
            }
            _ => {}
        }
    }
}

fn move_caret_with_optional_selection(
    document: &Document,
    editor: &mut EditorState,
    extending_selection: bool,
    move_right: bool,
) {
    let previous = editor.caret;
    editor.caret = if move_right {
        document.move_right(editor.caret)
    } else {
        document.move_left(editor.caret)
    };

    if extending_selection {
        if editor.selection_anchor.is_none() {
            editor.selection_anchor = Some(previous);
        }
        editor.selection_focus = Some(editor.caret);
    } else {
        editor.clear_selection();
    }
}

fn refresh_layout_if_dirty(
    mut editor: ResMut<EditorState>,
    document: Res<LoadedDocument>,
    mut layout: ResMut<LayoutResource>,
) {
    if !editor.layout_dirty {
        return;
    }

    let started = Instant::now();
    layout.cache = layout_document(&document.document);
    layout.layout_ms = started.elapsed().as_secs_f64() * 1000.0;
    editor.layout_dirty = false;
}

fn handle_scroll(
    mut wheel_events: MessageReader<MouseWheel>,
    keyboard: Res<ButtonInput<KeyCode>>,
    mut viewport: ResMut<ViewportState>,
    layout: Res<LayoutResource>,
) {
    for event in wheel_events.read() {
        let pixels = match event.unit {
            MouseScrollUnit::Line => event.y * 48.0,
            MouseScrollUnit::Pixel => event.y,
        };
        viewport.scroll_by(-pixels, layout.cache.total_height);
    }

    if keyboard.just_pressed(KeyCode::Home) {
        viewport.scroll_y = 0.0;
    }
    if keyboard.just_pressed(KeyCode::End) {
        viewport.scroll_by(layout.cache.total_height, layout.cache.total_height);
    }
    if keyboard.just_pressed(KeyCode::PageDown) {
        let page_delta = viewport.height * 0.85;
        viewport.scroll_by(page_delta, layout.cache.total_height);
    }
    if keyboard.just_pressed(KeyCode::PageUp) {
        let page_delta = viewport.height * 0.85;
        viewport.scroll_by(-page_delta, layout.cache.total_height);
    }
}

fn update_rendered_lines(
    layout: Res<LayoutResource>,
    viewport: Res<ViewportState>,
    document: Res<LoadedDocument>,
    mut metrics: ResMut<RenderMetrics>,
    mut slots: Query<(
        &DocumentLineSlot,
        &mut Text2d,
        &mut TextFont,
        &mut TextColor,
        &mut Transform,
        &mut Visibility,
    )>,
) {
    let started = Instant::now();
    let visible_lines =
        layout
            .cache
            .visible_lines(viewport.scroll_y, viewport.height, OVERSCAN_LINES);

    for (slot, mut text, mut font, mut color, mut transform, mut visibility) in &mut slots {
        let Some(line) = visible_lines.get(slot.slot) else {
            *visibility = Visibility::Hidden;
            continue;
        };

        text.0 = line.text.clone();
        font.font_size = font_size_for_kind(line.kind);
        *color = color_for_kind(line.kind);
        transform.translation.x = VIEWPORT_LEFT_X + line.x;
        transform.translation.y = VIEWPORT_TOP_Y - (line.y - viewport.scroll_y);
        *visibility = Visibility::Visible;
    }

    metrics.visible_lines = visible_lines.len();
    metrics.total_lines = layout.cache.lines.len();
    metrics.total_blocks = document.document.block_count();
    metrics.entity_count = slots.iter().len();
    metrics.layout_ms = layout.layout_ms;
    metrics.render_update_ms = started.elapsed().as_secs_f64() * 1000.0;
}

fn update_selection_markers(
    layout: Res<LayoutResource>,
    viewport: Res<ViewportState>,
    editor: Res<EditorState>,
    mut markers: Query<(
        &SelectionMarkerSlot,
        &mut Sprite,
        &mut Transform,
        &mut Visibility,
    )>,
) {
    let Some((selection_start, selection_end)) = editor.normalized_selection() else {
        for (_, _, _, mut visibility) in &mut markers {
            *visibility = Visibility::Hidden;
        }
        return;
    };

    let visible_lines =
        layout
            .cache
            .visible_lines(viewport.scroll_y, viewport.height, OVERSCAN_LINES);

    for (slot, mut sprite, mut transform, mut visibility) in &mut markers {
        let Some(line) = visible_lines.get(slot.slot) else {
            *visibility = Visibility::Hidden;
            continue;
        };
        let Some((start_col, end_col)) = selected_columns(line, selection_start, selection_end)
        else {
            *visibility = Visibility::Hidden;
            continue;
        };

        let width = ((end_col - start_col).max(1) as f32) * CARET_CHAR_WIDTH;
        transform.translation.x =
            VIEWPORT_LEFT_X + line.x + (start_col as f32 * CARET_CHAR_WIDTH) + (width * 0.5);
        transform.translation.y =
            VIEWPORT_TOP_Y - (line.y - viewport.scroll_y) - (line.line_height * 0.5);
        transform.translation.z = -1.0;
        sprite.custom_size = Some(Vec2::new(width, line.line_height));
        *visibility = Visibility::Visible;
    }
}

fn selected_columns(
    line: &layout::LaidOutLine,
    selection_start: TextPosition,
    selection_end: TextPosition,
) -> Option<(usize, usize)> {
    if line.block_index < selection_start.block_index
        || line.block_index > selection_end.block_index
    {
        return None;
    }

    let start_char = if line.block_index == selection_start.block_index {
        selection_start.char_index.max(line.char_start)
    } else {
        line.char_start
    };
    let end_char = if line.block_index == selection_end.block_index {
        selection_end.char_index.min(line.char_end)
    } else {
        line.char_end
    };

    if end_char <= start_char {
        return None;
    }

    Some((
        start_char.saturating_sub(line.char_start),
        end_char.saturating_sub(line.char_start),
    ))
}

fn update_caret_marker(
    layout: Res<LayoutResource>,
    viewport: Res<ViewportState>,
    editor: Res<EditorState>,
    marker: Single<(&mut Transform, &mut Sprite, &mut Visibility), With<CaretMarker>>,
) {
    let (mut transform, mut sprite, mut visibility) = marker.into_inner();
    let Some((x, y, height)) = caret_screen_position(&layout.cache, &viewport, editor.caret) else {
        *visibility = Visibility::Hidden;
        return;
    };

    if !(VIEWPORT_TOP_Y - viewport.height..=VIEWPORT_TOP_Y).contains(&y) {
        *visibility = Visibility::Hidden;
        return;
    }

    transform.translation.x = x;
    transform.translation.y = y - (height * 0.5);
    transform.translation.z = 2.0;
    sprite.custom_size = Some(Vec2::new(CARET_WIDTH, height));
    *visibility = Visibility::Visible;
}

fn caret_screen_position(
    layout: &LayoutCache,
    viewport: &ViewportState,
    caret: TextPosition,
) -> Option<(f32, f32, f32)> {
    let line = layout
        .lines
        .iter()
        .filter(|line| line.block_index == caret.block_index)
        .find(|line| caret.char_index >= line.char_start && caret.char_index <= line.char_end)
        .or_else(|| {
            layout
                .lines
                .iter()
                .rev()
                .find(|line| line.block_index == caret.block_index)
        })?;

    let column = caret.char_index.saturating_sub(line.char_start);
    Some((
        VIEWPORT_LEFT_X + line.x + (column as f32 * CARET_CHAR_WIDTH),
        VIEWPORT_TOP_Y - (line.y - viewport.scroll_y),
        line.line_height,
    ))
}

fn update_metrics(
    time: Res<Time>,
    render_metrics: Res<RenderMetrics>,
    viewport: Res<ViewportState>,
    metrics: Single<&mut Text2d, With<MetricsText>>,
) {
    let delta_ms = time.delta_secs_f64() * 1000.0;
    let fps = if delta_ms > 0.0 {
        1000.0 / delta_ms
    } else {
        0.0
    };
    let mut metrics = metrics.into_inner();
    metrics.0 = format!(
        "frame: {delta_ms:.2} ms | approx fps: {fps:.1}\nscroll: {:.0}px | blocks: {} | lines: {} | visible: {} | entities: {}\nlayout: {:.2} ms | render update: {:.2} ms\nclick/drag to place caret or select; type, Backspace/Delete, Enter, arrows, Shift+arrows; Tab or F1-F9 switches fixtures",
        viewport.scroll_y,
        render_metrics.total_blocks,
        render_metrics.total_lines,
        render_metrics.visible_lines,
        render_metrics.entity_count,
        render_metrics.layout_ms,
        render_metrics.render_update_ms,
    );
}

fn is_printable_char(chr: char) -> bool {
    let is_private_use = ('\u{e000}'..='\u{f8ff}').contains(&chr)
        || ('\u{f0000}'..='\u{ffffd}').contains(&chr)
        || ('\u{100000}'..='\u{10fffd}').contains(&chr);

    !is_private_use && !chr.is_ascii_control()
}
