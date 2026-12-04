<script setup lang="ts">
/** A labelled form control; the label above, or beside with `inline`. / 带标签的表单项 */
defineProps<{ label: string; inline?: boolean }>();
</script>

<template>
  <label class="ui-field" :class="{ inline }">
    <span class="ui-field-label">{{ label }}</span>
    <slot />
  </label>
</template>

<style scoped>
.ui-field {
  display: flex;
  flex-direction: column;
  gap: var(--space-1);
  color: var(--muted);
  font-size: var(--text-sm);
}

.ui-field.inline {
  display: inline-flex;
  flex-direction: row;
  align-items: center;
}

.ui-field-label {
  white-space: nowrap;
}

/* stacked: the control fills the field; inline: it keeps its own width */
.ui-field:not(.inline) > :deep(.el-input-number) {
  width: 100%;
}
</style>
