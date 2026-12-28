<script setup lang="ts">
import { useData } from "vitepress";
import { computed, onMounted, ref, watch } from "vue";

const props = defineProps<{ encoded: string }>();
const { isDark, lang } = useData();
const zh = computed(() => lang.value === "zh-CN");
const svg = ref("");
const failed = ref(false);

async function render() {
  try {
    const { default: mermaid } = await import("mermaid");
    mermaid.initialize({
      startOnLoad: false,
      securityLevel: "strict",
      theme: isDark.value ? "dark" : "neutral",
    });
    const result = await mermaid.render(`diagram-${crypto.randomUUID()}`, decodeURIComponent(props.encoded));
    svg.value = result.svg;
    failed.value = false;
  } catch {
    failed.value = true;
  }
}

onMounted(render);
watch([isDark, () => props.encoded], render);
</script>

<template>
  <p v-if="failed">{{ zh ? "架构图加载失败。" : "Could not render diagram." }}</p>
  <div v-else class="diagram" role="img" :aria-label="zh ? '系统架构图' : 'Architecture diagram'" v-html="svg" />
</template>

<style scoped>
.diagram {
  margin: 24px 0;
  text-align: center;
  overflow-x: auto;
}
.diagram :deep(svg) {
  height: auto;
  margin: auto;
}
</style>
