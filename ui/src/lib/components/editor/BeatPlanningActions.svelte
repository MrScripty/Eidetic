<script lang="ts">
  let {
    childLevelName,
    hasChildren,
    planning,
    notes,
    onplan,
  }: {
    childLevelName: string;
    hasChildren: boolean;
    planning: boolean;
    notes: string;
    onplan: () => void;
  } = $props();
</script>

<div class="beat-actions">
  <button type="button" class="quiet-button" onclick={onplan} disabled={planning || !notes.trim()}>
    {planning
      ? 'Planning'
      : hasChildren
        ? `Plan ${childLevelName.toLowerCase()}s again`
        : `Plan ${childLevelName.toLowerCase()}s with AI`}
  </button>
</div>
