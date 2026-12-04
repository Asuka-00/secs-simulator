<script setup lang="ts">
/**
 * Title of a panel or section, an optional count, and its actions on the right.
 * `bar` adds the padding and bottom rule of a panel's top bar. / 面板与分区标题
 */
defineProps<{ title: string; count?: number; bar?: boolean }>();
</script>

<template>
  <header class="ui-panel-head" :class="{ bar }">
    <span class="ui-heading">{{ title }}</span>
    <span v-if="count !== undefined" class="ui-muted">{{ count }}</span>
    <div v-if="$slots.default" class="ui-panel-actions">
      <slot />
    </div>
  </header>
</template>

<style scoped>
.ui-panel-head {
  display: flex;
  flex-shrink: 0;
  align-items: center;
  gap: var(--space-2);
}

.ui-panel-head.bar {
  padding: var(--space-2);
  border-bottom: 1px solid var(--border);
}

.ui-panel-actions {
  display: flex;
  align-items: center;
  gap: var(--space-1);
  margin-left: auto;
}
</style>
