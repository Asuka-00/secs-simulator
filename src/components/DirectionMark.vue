<script setup lang="ts">
/**
 * Direction of a catalog message. The arrow is relative to this session
 * (→ we send, ← we receive); the text is the absolute direction.
 * 箭头相对本会话角色（→ 本端发送，← 本端接收），文字为绝对方向。
 */
import { computed, inject, type Ref } from "vue";
import { useI18n } from "vue-i18n";
import type { Role } from "../types/session";
import { directionText } from "../utils/messageTree";

const props = defineProps<{ direction: string }>();
const { t } = useI18n();
const role = inject<Ref<Role>>("sessionRole")!;

const text = computed(() => directionText(props.direction));
const outbound = computed(() => (text.value === "H->E") === (role.value === "host"));
const hint = computed(() => `${text.value} · ${t(outbound.value ? "log.tx" : "log.rx")}`);
</script>

<template>
  <span class="dir-mark" :class="outbound ? 'out' : 'in'" role="img" :title="hint" :aria-label="hint">
    <span class="arrow">{{ outbound ? "→" : "←" }}</span>{{ text }}
  </span>
</template>

<style scoped>
.dir-mark {
  flex-shrink: 0;
  display: inline-flex;
  align-items: center;
  gap: 2px;
  padding: 0 var(--space-1);
  font-family: var(--font-mono);
  font-size: var(--text-sm);
  line-height: 16px;
  letter-spacing: 0;
}

.arrow {
  font-weight: 700;
}

.out {
  color: var(--arr-h2e-fg);
  background: var(--arr-h2e-bg);
}

.in {
  color: var(--arr-e2h-fg);
  background: var(--arr-e2h-bg);
}
</style>
