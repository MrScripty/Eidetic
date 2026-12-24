//! The order scenes happen in, derived from screen order and the writer's
//! placements. Nothing here is stored: moving a scene moves its facts.
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Placement {
    Before(u32),
    After(u32),
    BeforeStory,
}

impl Placement {
    pub fn anchor(self) -> Option<u32> {
        match self {
            Self::Before(anchor) | Self::After(anchor) => Some(anchor),
            Self::BeforeStory => None,
        }
    }
}

/// Order scenes given in screen order. A scene whose anchor is gone keeps its
/// place on screen. Several scenes placed on one side of the same anchor keep
/// their screen order. Every scene is returned exactly once, whatever the input.
pub fn story_order(scenes: &[(u32, Option<Placement>)]) -> Vec<u32> {
    #[derive(Default)]
    struct Attached {
        before: Vec<u32>,
        after: Vec<u32>,
    }
    let live: HashMap<u32, usize> = scenes
        .iter()
        .enumerate()
        .map(|(index, (scene, _))| (*scene, index))
        .collect();
    let mut attached: HashMap<u32, Attached> = HashMap::new();
    let (mut before_story, mut on_screen) = (Vec::new(), Vec::new());
    for (scene, placement) in scenes {
        match placement {
            Some(Placement::BeforeStory) => before_story.push(*scene),
            Some(Placement::Before(anchor)) if live.contains_key(anchor) => {
                attached.entry(*anchor).or_default().before.push(*scene);
            }
            Some(Placement::After(anchor)) if live.contains_key(anchor) => {
                attached.entry(*anchor).or_default().after.push(*scene);
            }
            _ => on_screen.push(*scene),
        }
    }

    enum Step {
        Open(u32),
        Emit(u32),
    }
    let mut order = Vec::with_capacity(scenes.len());
    let mut placed = vec![false; scenes.len()];
    let mut walk = |roots: Vec<u32>, order: &mut Vec<u32>| {
        let mut stack: Vec<Step> = roots.into_iter().rev().map(Step::Open).collect();
        while let Some(step) = stack.pop() {
            match step {
                Step::Open(scene) => {
                    // Reverse push: before-scenes come off the stack first.
                    if let Some(children) = attached.remove(&scene) {
                        stack.extend(children.after.into_iter().rev().map(Step::Open));
                        stack.push(Step::Emit(scene));
                        stack.extend(children.before.into_iter().rev().map(Step::Open));
                    } else {
                        stack.push(Step::Emit(scene));
                    }
                }
                Step::Emit(scene) => {
                    if !std::mem::replace(&mut placed[live[&scene]], true) {
                        order.push(scene);
                    }
                }
            }
        }
    };
    walk(before_story, &mut order);
    walk(on_screen, &mut order);
    // Writes refuse cycles. If one is stored anyway, no scene may be lost.
    order.extend(
        scenes
            .iter()
            .filter(|(scene, _)| !placed[live[scene]])
            .map(|(scene, _)| *scene),
    );
    order
}

/// The scenes in the loop that placing `scene` would create, if any. Anchors of
/// deleted scenes count too, because undoing the deletion would bring them back.
pub fn placement_cycle(
    placements: &HashMap<u32, Placement>,
    scene: u32,
    placement: Placement,
) -> Option<Vec<u32>> {
    let mut path = vec![scene];
    let mut next = placement.anchor();
    while let Some(current) = next {
        if current == scene {
            return Some(path);
        }
        if path.contains(&current) {
            return None;
        }
        path.push(current);
        next = placements.get(&current).and_then(|placed| placed.anchor());
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use Placement::*;

    #[test]
    fn screen_order_is_the_default_and_flashbacks_move() {
        assert_eq!(story_order(&[(1, None), (2, None)]), [1, 2]);
        let scenes = [
            (1, None),
            (2, None),
            (3, Some(BeforeStory)),
            (4, Some(Before(2))),
            (5, Some(After(4))),
            (6, Some(After(1))),
        ];
        assert_eq!(story_order(&scenes), [3, 1, 6, 4, 5, 2]);
    }

    #[test]
    fn scenes_on_one_side_of_an_anchor_keep_screen_order() {
        let scenes = [
            (9, Some(Before(1))),
            (1, None),
            (3, Some(Before(1))),
            (2, Some(After(1))),
            (8, Some(After(1))),
        ];
        assert_eq!(story_order(&scenes), [9, 3, 1, 2, 8]);
    }

    #[test]
    fn a_deleted_anchor_leaves_the_scene_on_screen() {
        assert_eq!(
            story_order(&[(1, None), (2, Some(Before(7))), (3, None)]),
            [1, 2, 3]
        );
    }

    #[test]
    fn cycles_are_found_and_a_stored_one_loses_no_scene() {
        let placements = HashMap::from([(1, After(2)), (2, Before(3))]);
        assert_eq!(
            placement_cycle(&placements, 3, After(1)),
            Some(vec![3, 1, 2])
        );
        assert_eq!(placement_cycle(&placements, 3, After(3)), Some(vec![3]));
        assert_eq!(placement_cycle(&placements, 3, After(4)), None);
        assert_eq!(placement_cycle(&placements, 3, BeforeStory), None);
        assert_eq!(
            story_order(&[(4, None), (1, Some(After(2))), (2, Some(After(1)))]),
            [4, 1, 2]
        );
    }

    #[test]
    fn long_chains_do_not_recurse() {
        let scenes: Vec<_> = (0..20_000)
            .map(|scene| (scene, (scene > 0).then(|| Before(scene - 1))))
            .collect();
        let expected: Vec<_> = (0..20_000).rev().collect();
        assert_eq!(story_order(&scenes), expected);
    }
}
