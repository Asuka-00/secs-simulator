<script setup lang="ts">
/**
 * Hidden file input; call `open()` from any button or menu item.
 * 隐藏的文件选择框：用任意按钮调用 open()。
 */
import { ref } from "vue";

defineProps<{ accept: string }>();
const emit = defineEmits<{ pick: [file: File] }>();
const input = ref<HTMLInputElement | null>(null);

function onChange(ev: Event) {
  const el = ev.target as HTMLInputElement;
  const file = el.files?.[0];
  el.value = ""; // so the same file can be picked again
  if (file) emit("pick", file);
}

defineExpose({ open: () => input.value?.click() });
</script>

<template>
  <input ref="input" type="file" :accept="accept" hidden @change="onChange" />
</template>
