<template>
  <div v-if="logs.length > 0" class="log-section">
    <div class="section-title">{{ $t('common.log') }}</div>
    <el-scrollbar class="log-container" ref="logContainer" max-height="220px">
      <div v-for="(log, i) in logs" :key="i">{{ log }}</div>
    </el-scrollbar>
  </div>
</template>

<script setup lang="ts">
import { ref, computed, watch, nextTick } from 'vue'
import { useTaskStore } from '@/stores/task'

const taskStore = useTaskStore()
const logs = computed(() => taskStore.logs)
const logContainer = ref<any>()

watch(logs, () => {
  nextTick(() => {
    if (logContainer.value) {
      logContainer.value.setScrollTop(logContainer.value.wrapRef?.scrollHeight ?? 0)
    }
  })
}, { deep: true })
</script>
