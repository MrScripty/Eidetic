use bevy::prelude::Resource;
use eidetic_core::contracts::{
    AffectValueId, Arousal, BibleRenderGraphProjection, EmotionalIntensity,
    TimelineRenderProjection, Valence,
};
use eidetic_core::timeline::node::{ContentStatus, NodeId, StoryLevel};
use eidetic_core::timeline::relationship::{RelationshipId, RelationshipType};
use eidetic_core::timeline::track::TrackId;
use serde::{Deserialize, Serialize};

use crate::{BibleGraphRendererApp, BibleGraphRendererError};

pub const BIBLE_GRAPH_WORKSPACE_TIMELINE_PANEL_WIDTH: f32 = 760.0;
pub const BIBLE_GRAPH_WORKSPACE_TIMELINE_PANEL_HEIGHT: f32 = 150.0;
pub const BIBLE_GRAPH_WORKSPACE_TIMELINE_PANEL_DEPTH: f32 = 4.0;
const WORKSPACE_TIMELINE_HORIZONTAL_PADDING: f32 = 24.0;
const WORKSPACE_TIMELINE_TOP_PADDING: f32 = 22.0;
const WORKSPACE_TIMELINE_CLIP_HEIGHT: f32 = 16.0;
const WORKSPACE_TIMELINE_TRACK_GAP: f32 = 7.0;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BibleGraphWorkspaceProjection {
    pub graph: BibleRenderGraphProjection,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeline: Option<TimelineRenderProjection>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BibleGraphWorkspaceTimelineSceneStats {
    pub track_count: usize,
    pub clip_count: usize,
    pub relationship_count: usize,
    pub affect_overlay_count: usize,
    pub total_duration_ms: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct BibleGraphWorkspaceTimelineVisualSnapshot {
    pub panel_width: f32,
    pub panel_height: f32,
    pub tracks: Vec<BibleGraphWorkspaceTimelineTrackVisual>,
    pub clips: Vec<BibleGraphWorkspaceTimelineClipVisual>,
    #[serde(default)]
    pub relationships: Vec<BibleGraphWorkspaceTimelineRelationshipVisual>,
    #[serde(default)]
    pub affect_overlays: Vec<BibleGraphWorkspaceTimelineAffectOverlayVisual>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub playhead: Option<BibleGraphWorkspaceTimelinePlayheadVisual>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BibleGraphWorkspaceTimelineTrackVisual {
    pub track_id: TrackId,
    pub level: StoryLevel,
    pub label: String,
    pub y: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BibleGraphWorkspaceTimelineClipVisual {
    pub node_id: NodeId,
    pub track_id: TrackId,
    pub level: StoryLevel,
    pub label: String,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub start_ms: u64,
    pub end_ms: u64,
    pub selected: bool,
    pub color_rgb: [f32; 3],
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BibleGraphWorkspaceTimelineRelationshipVisual {
    pub relationship_id: RelationshipId,
    pub from_node_id: NodeId,
    pub to_node_id: NodeId,
    pub relationship_type: RelationshipType,
    pub start_x: f32,
    pub start_y: f32,
    pub end_x: f32,
    pub end_y: f32,
    pub center_x: f32,
    pub center_y: f32,
    pub length: f32,
    pub angle_radians: f32,
    pub color_rgb: [f32; 3],
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BibleGraphWorkspaceTimelineAffectOverlayVisual {
    pub affect_id: AffectValueId,
    pub node_id: NodeId,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub start_ms: u64,
    pub end_ms: u64,
    pub valence: Valence,
    pub arousal: Arousal,
    pub intensity: EmotionalIntensity,
    pub color_rgb: [f32; 3],
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BibleGraphWorkspaceTimelinePlayheadVisual {
    pub position_ms: u64,
    pub x: f32,
    pub y: f32,
    pub height: f32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BibleGraphWorkspaceTimelineAnchor {
    #[default]
    CameraAnchoredPanel,
    WorldAnchoredTimeline,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum BibleGraphWorkspaceTimelinePresentationMode {
    CameraAnchoredPanel,
    WorldAnchoredTimeline,
    Transitioning {
        from: BibleGraphWorkspaceTimelineAnchor,
        to: BibleGraphWorkspaceTimelineAnchor,
        progress: f32,
    },
}

impl Default for BibleGraphWorkspaceTimelinePresentationMode {
    fn default() -> Self {
        Self::CameraAnchoredPanel
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Resource)]
pub struct BibleGraphWorkspaceTimelinePresentation {
    pub mode: BibleGraphWorkspaceTimelinePresentationMode,
    pub camera_distance: f32,
    pub viewport_offset_x: f32,
    pub viewport_offset_y: f32,
}

impl Default for BibleGraphWorkspaceTimelinePresentation {
    fn default() -> Self {
        Self {
            mode: BibleGraphWorkspaceTimelinePresentationMode::CameraAnchoredPanel,
            camera_distance: 420.0,
            viewport_offset_x: 0.0,
            viewport_offset_y: -0.22,
        }
    }
}

#[derive(Resource, Default)]
struct BibleGraphWorkspaceTimelineState {
    projection: Option<TimelineRenderProjection>,
    scene_stats: BibleGraphWorkspaceTimelineSceneStats,
    visual_snapshot: BibleGraphWorkspaceTimelineVisualSnapshot,
}

pub(crate) fn insert_workspace_resources(app: &mut bevy::prelude::App) {
    app.insert_resource(BibleGraphWorkspaceTimelineState::default());
    app.insert_resource(BibleGraphWorkspaceTimelinePresentation::default());
}

impl BibleGraphRendererApp {
    pub fn set_workspace_projection(
        &mut self,
        projection: BibleGraphWorkspaceProjection,
    ) -> Result<(), BibleGraphRendererError> {
        let active_timeline_ms = projection.graph.active_timeline_ms;
        self.set_projection(projection.graph)?;
        self.set_workspace_timeline_projection(projection.timeline, active_timeline_ms);
        Ok(())
    }

    pub fn workspace_timeline_scene_stats(&self) -> BibleGraphWorkspaceTimelineSceneStats {
        self.app
            .world()
            .resource::<BibleGraphWorkspaceTimelineState>()
            .scene_stats
    }

    pub fn workspace_has_timeline_projection(&self) -> bool {
        self.app
            .world()
            .resource::<BibleGraphWorkspaceTimelineState>()
            .projection
            .is_some()
    }

    pub fn workspace_timeline_visual_snapshot(&self) -> BibleGraphWorkspaceTimelineVisualSnapshot {
        self.app
            .world()
            .resource::<BibleGraphWorkspaceTimelineState>()
            .visual_snapshot
            .clone()
    }

    pub fn workspace_timeline_presentation(&self) -> BibleGraphWorkspaceTimelinePresentation {
        *self
            .app
            .world()
            .resource::<BibleGraphWorkspaceTimelinePresentation>()
    }

    pub fn set_workspace_timeline_presentation_mode(
        &mut self,
        mode: BibleGraphWorkspaceTimelinePresentationMode,
    ) -> Result<(), BibleGraphRendererError> {
        validate_timeline_presentation_mode(mode)?;
        self.app
            .world_mut()
            .resource_mut::<BibleGraphWorkspaceTimelinePresentation>()
            .mode = mode;
        Ok(())
    }

    fn set_workspace_timeline_projection(
        &mut self,
        projection: Option<TimelineRenderProjection>,
        active_timeline_ms: Option<u64>,
    ) {
        let scene_stats = projection
            .as_ref()
            .map(timeline_scene_stats)
            .unwrap_or_default();
        let visual_snapshot = projection
            .as_ref()
            .map(|projection| {
                build_workspace_timeline_visual_snapshot(projection, active_timeline_ms)
            })
            .unwrap_or_default();
        let mut timeline_state = self
            .app
            .world_mut()
            .resource_mut::<BibleGraphWorkspaceTimelineState>();
        timeline_state.projection = projection;
        timeline_state.scene_stats = scene_stats;
        timeline_state.visual_snapshot = visual_snapshot;
    }
}

fn validate_timeline_presentation_mode(
    mode: BibleGraphWorkspaceTimelinePresentationMode,
) -> Result<(), BibleGraphRendererError> {
    match mode {
        BibleGraphWorkspaceTimelinePresentationMode::Transitioning { progress, .. }
            if !(0.0..=1.0).contains(&progress) =>
        {
            Err(BibleGraphRendererError::InvalidTimelinePresentationProgress)
        }
        _ => Ok(()),
    }
}

fn timeline_scene_stats(
    projection: &TimelineRenderProjection,
) -> BibleGraphWorkspaceTimelineSceneStats {
    BibleGraphWorkspaceTimelineSceneStats {
        track_count: projection.tracks.len(),
        clip_count: projection.clips.len(),
        relationship_count: projection.relationships.len(),
        affect_overlay_count: projection.affect_overlays.len(),
        total_duration_ms: projection.total_duration_ms,
    }
}

fn build_workspace_timeline_visual_snapshot(
    projection: &TimelineRenderProjection,
    active_timeline_ms: Option<u64>,
) -> BibleGraphWorkspaceTimelineVisualSnapshot {
    let panel_width = BIBLE_GRAPH_WORKSPACE_TIMELINE_PANEL_WIDTH;
    let panel_height = BIBLE_GRAPH_WORKSPACE_TIMELINE_PANEL_HEIGHT;
    let usable_width = panel_width - (WORKSPACE_TIMELINE_HORIZONTAL_PADDING * 2.0);
    let duration_ms = projection.total_duration_ms.max(1);
    let mut tracks = projection.tracks.clone();
    tracks.sort_by_key(|track| track.sort_order);

    let track_visuals = tracks
        .iter()
        .enumerate()
        .map(
            |(track_index, track)| BibleGraphWorkspaceTimelineTrackVisual {
                track_id: track.track_id,
                level: track.level,
                label: track.label.clone(),
                y: timeline_track_y(track_index, panel_height),
            },
        )
        .collect::<Vec<_>>();

    let clips = projection
        .clips
        .iter()
        .filter_map(|clip| {
            let track_index = tracks
                .iter()
                .position(|track| track.track_id == clip.track_id)?;
            let start_ratio = clip.start_ms as f32 / duration_ms as f32;
            let end_ratio = clip.end_ms.min(duration_ms) as f32 / duration_ms as f32;
            let width = ((end_ratio - start_ratio).max(0.0) * usable_width).max(1.0);
            let x_start = -(panel_width / 2.0)
                + WORKSPACE_TIMELINE_HORIZONTAL_PADDING
                + (start_ratio * usable_width);
            let selected = projection.selected_node_id.as_ref() == Some(&clip.node_id);
            Some(BibleGraphWorkspaceTimelineClipVisual {
                node_id: clip.node_id,
                track_id: clip.track_id,
                level: clip.level,
                label: clip.name.clone(),
                x: x_start + (width / 2.0),
                y: timeline_track_y(track_index, panel_height),
                width,
                height: if selected {
                    WORKSPACE_TIMELINE_CLIP_HEIGHT + 4.0
                } else {
                    WORKSPACE_TIMELINE_CLIP_HEIGHT
                },
                start_ms: clip.start_ms,
                end_ms: clip.end_ms,
                selected,
                color_rgb: workspace_timeline_clip_color_rgb(
                    clip.level,
                    clip.locked,
                    clip.content_status,
                    selected,
                ),
            })
        })
        .collect::<Vec<_>>();
    let relationships = projection
        .relationships
        .iter()
        .filter_map(|relationship| {
            let from = clips
                .iter()
                .find(|clip| clip.node_id == relationship.from_node_id)?;
            let to = clips
                .iter()
                .find(|clip| clip.node_id == relationship.to_node_id)?;
            let start_x = from.x;
            let start_y = from.y + (from.height / 2.0) + 6.0;
            let end_x = to.x;
            let end_y = to.y + (to.height / 2.0) + 6.0;
            let delta_x = end_x - start_x;
            let delta_y = end_y - start_y;
            let length = (delta_x.mul_add(delta_x, delta_y * delta_y))
                .sqrt()
                .max(1.0);
            Some(BibleGraphWorkspaceTimelineRelationshipVisual {
                relationship_id: relationship.relationship_id,
                from_node_id: relationship.from_node_id,
                to_node_id: relationship.to_node_id,
                relationship_type: relationship.relationship_type.clone(),
                start_x,
                start_y,
                end_x,
                end_y,
                center_x: start_x + (delta_x / 2.0),
                center_y: start_y + (delta_y / 2.0),
                length,
                angle_radians: delta_y.atan2(delta_x),
                color_rgb: workspace_timeline_relationship_color_rgb(
                    &relationship.relationship_type,
                ),
            })
        })
        .collect::<Vec<_>>();
    let affect_overlays = projection
        .affect_overlays
        .iter()
        .filter_map(|affect| {
            let clip = clips.iter().find(|clip| clip.node_id == affect.node_id)?;
            let visible_start_ms = affect.start_ms.min(duration_ms);
            let visible_end_ms = affect.end_ms.min(duration_ms);
            if visible_end_ms <= visible_start_ms {
                return None;
            }
            let start_ratio = visible_start_ms as f32 / duration_ms as f32;
            let end_ratio = visible_end_ms as f32 / duration_ms as f32;
            let width = ((end_ratio - start_ratio).max(0.0) * usable_width).max(1.0);
            let x_start = -(panel_width / 2.0)
                + WORKSPACE_TIMELINE_HORIZONTAL_PADDING
                + (start_ratio * usable_width);
            let height = workspace_timeline_affect_height(affect.intensity);
            Some(BibleGraphWorkspaceTimelineAffectOverlayVisual {
                affect_id: affect.affect_id,
                node_id: affect.node_id,
                x: x_start + (width / 2.0),
                y: clip.y - (clip.height / 2.0) - (height / 2.0) - 4.0,
                width,
                height,
                start_ms: affect.start_ms,
                end_ms: affect.end_ms,
                valence: affect.valence,
                arousal: affect.arousal,
                intensity: affect.intensity,
                color_rgb: workspace_timeline_affect_color_rgb(affect.valence),
            })
        })
        .collect::<Vec<_>>();
    let playhead = active_timeline_ms
        .filter(|position_ms| *position_ms <= duration_ms)
        .map(|position_ms| {
            let position_ratio = position_ms as f32 / duration_ms as f32;
            let x = -(panel_width / 2.0)
                + WORKSPACE_TIMELINE_HORIZONTAL_PADDING
                + (position_ratio * usable_width);
            BibleGraphWorkspaceTimelinePlayheadVisual {
                position_ms,
                x,
                y: 0.0,
                height: (panel_height - (WORKSPACE_TIMELINE_TOP_PADDING * 1.5)).max(1.0),
            }
        });

    BibleGraphWorkspaceTimelineVisualSnapshot {
        panel_width,
        panel_height,
        tracks: track_visuals,
        clips,
        relationships,
        affect_overlays,
        playhead,
    }
}

fn timeline_track_y(track_index: usize, panel_height: f32) -> f32 {
    (panel_height / 2.0)
        - WORKSPACE_TIMELINE_TOP_PADDING
        - (track_index as f32 * (WORKSPACE_TIMELINE_CLIP_HEIGHT + WORKSPACE_TIMELINE_TRACK_GAP))
}

fn workspace_timeline_clip_color_rgb(
    level: StoryLevel,
    locked: bool,
    content_status: ContentStatus,
    selected: bool,
) -> [f32; 3] {
    if selected {
        return [0.957, 0.769, 0.188];
    }
    if locked {
        return [0.431, 0.455, 0.502];
    }
    match content_status {
        ContentStatus::Generating => [0.937, 0.706, 0.294],
        ContentStatus::HasContent => [0.282, 0.686, 0.424],
        ContentStatus::NotesOnly => match level {
            StoryLevel::Premise => [0.576, 0.412, 0.776],
            StoryLevel::Act => [0.518, 0.553, 0.859],
            StoryLevel::Sequence => [0.376, 0.592, 0.827],
            StoryLevel::Scene => [0.342, 0.655, 0.691],
            StoryLevel::Beat => [0.451, 0.714, 0.455],
        },
        ContentStatus::Empty => [0.188, 0.227, 0.298],
    }
}

fn workspace_timeline_relationship_color_rgb(relationship_type: &RelationshipType) -> [f32; 3] {
    match relationship_type {
        RelationshipType::Causal => [0.93, 0.68, 0.28],
        RelationshipType::Convergence { .. } => [0.47, 0.78, 0.86],
        RelationshipType::Thematic => [0.73, 0.57, 0.84],
    }
}

fn workspace_timeline_affect_color_rgb(valence: Valence) -> [f32; 3] {
    match valence.basis_points() {
        value if value < -150 => [0.376, 0.592, 0.827],
        value if value > 150 => [0.282, 0.686, 0.424],
        _ => [0.933, 0.831, 0.455],
    }
}

fn workspace_timeline_affect_height(intensity: EmotionalIntensity) -> f32 {
    let ratio = intensity.basis_points() as f32 / 1_000.0;
    3.0 + (5.0 * ratio)
}
