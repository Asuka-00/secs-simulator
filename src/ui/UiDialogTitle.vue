<script setup lang="ts">
/** For `<el-dialog>`'s #header slot; give the dialog the same `title` so it has an accessible name. / 弹窗标题与副标题 */
defineProps<{ title: string; sub?: string }>();
</script>

<template>
  <div class="ui-dialog-title">{{ title }}</div>
  <div v-if="sub" class="ui-dialog-sub">{{ sub }}</div>
</template>

<style scoped>
.ui-dialog-title {
  font-size: var(--text-md);
  font-weight: 600;
}

.ui-dialog-sub {
  margin-top: var(--space-1);
  color: var(--muted);
  font-family: var(--font-mono);
  font-size: var(--text-sm);
  word-break: break-all;
}
</style>
