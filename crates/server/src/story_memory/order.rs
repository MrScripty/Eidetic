//! Scenes as stored, in the order they happen.
use std::collections::HashMap;

use eidetic_core::story::scene_order::{Placement, story_order};
use rusqlite::Connection;
use serde::Serialize;

use crate::history_store::HistoryStoreError;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Scene {
    pub number: u32,
    pub node_id: String,
    pub title: String,
    /// Position on screen, from zero.
    pub screen: usize,
    /// The writer placed this scene; otherwise it is assumed to happen where shown.
    pub placed: bool,
    /// The scene it was placed against is gone, so it is back at its screen place.
    pub lost_anchor: bool,
    #[serde(skip)]
    pub(crate) placement: Option<Placement>,
    pub placed_event_id: Option<String>,
}

impl Scene {
    pub(crate) fn handle(&self) -> String {
        format!("S{}", self.number)
    }

    pub(crate) fn label(&self) -> String {
        format!("S{} {}", self.number, self.title)
    }
}

pub(crate) struct StoryOrder {
    /// In story order.
    pub scenes: Vec<Scene>,
    rank: HashMap<u32, usize>,
    ranks_json: String,
}

impl StoryOrder {
    pub fn load(conn: &Connection) -> Result<Self, HistoryStoreError> {
        let mut statement = conn.prepare_cached(
            "SELECT s.number, n.id, n.name, s.placement, s.anchor, s.placed_event_id
             FROM nodes n JOIN story_scenes s ON s.node_id = n.id
             WHERE n.level = 'Scene'
             ORDER BY n.start_ms, n.sort_order, n.id",
        )?;
        let on_screen = statement
            .query_map([], |row| {
                let anchor = row.get::<_, Option<u32>>(4)?;
                let placement = match (row.get::<_, Option<String>>(3)?.as_deref(), anchor) {
                    (Some("before"), Some(anchor)) => Some(Placement::Before(anchor)),
                    (Some("after"), Some(anchor)) => Some(Placement::After(anchor)),
                    (Some("before_story"), None) => Some(Placement::BeforeStory),
                    _ => None,
                };
                Ok(Scene {
                    number: row.get(0)?,
                    node_id: row.get(1)?,
                    title: row.get(2)?,
                    screen: 0,
                    placed: placement.is_some(),
                    lost_anchor: false,
                    placement,
                    placed_event_id: row.get(5)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let order = story_order(
            &on_screen
                .iter()
                .map(|scene| (scene.number, scene.placement))
                .collect::<Vec<_>>(),
        );
        let rank: HashMap<u32, usize> = order
            .iter()
            .enumerate()
            .map(|(rank, number)| (*number, rank))
            .collect();
        let highest = order.iter().max().map_or(0, |number| *number as usize + 1);
        let by_number: Vec<Option<usize>> = (0..highest)
            .map(|number| rank.get(&(number as u32)).copied())
            .collect();
        let mut scenes: Vec<Option<Scene>> = vec![None; order.len()];
        for (screen, mut scene) in on_screen.into_iter().enumerate() {
            scene.screen = screen;
            scene.lost_anchor = scene
                .placement
                .and_then(Placement::anchor)
                .is_some_and(|anchor| !rank.contains_key(&anchor));
            let at = rank[&scene.number];
            scenes[at] = Some(scene);
        }
        Ok(Self {
            scenes: scenes.into_iter().flatten().collect(),
            rank,
            ranks_json: serde_json::to_string(&by_number)?,
        })
    }

    /// Each scene number's rank, as a JSON array a query can index with `->>`.
    pub fn ranks_json(&self) -> &str {
        &self.ranks_json
    }

    pub fn rank(&self, scene: u32) -> Option<usize> {
        self.rank.get(&scene).copied()
    }

    pub fn get(&self, scene: u32) -> Option<&Scene> {
        self.rank(scene).map(|rank| &self.scenes[rank])
    }

    pub fn by_node(&self, node_id: &str) -> Option<&Scene> {
        self.scenes.iter().find(|scene| scene.node_id == node_id)
    }

    pub fn on_screen(&self, position: usize) -> Option<&Scene> {
        self.scenes.iter().find(|scene| scene.screen == position)
    }
}
