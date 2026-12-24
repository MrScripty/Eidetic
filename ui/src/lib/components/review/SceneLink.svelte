<script lang="ts">
  import './review.css';
  import type { StorySceneRef } from '$lib/storyReviewTypes.js';
  import { openScene, sceneTitle } from '$lib/stores/toCheck.svelte.js';

  let { scene }: { scene: StorySceneRef } = $props();
</script>

<button type="button" class="review-link" onclick={() => void openScene(scene.node_id)}
  >{sceneTitle(scene)}</button
>
