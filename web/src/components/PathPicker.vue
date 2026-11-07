<template>
  <div class="path-picker">
    <el-input
      :model-value="String(modelValue ?? '')"
      :placeholder="placeholder"
      :type="multiple ? 'textarea' : 'text'"
      :rows="multiple ? 3 : undefined"
      :readonly="isTauri"
      class="path-picker-input"
      @update:model-value="$emit('update:modelValue', $event)"
    >
      <template #append>
        <!-- 桌面端走系统文件对话框；浏览器端保留手输（系统对话框不可用，原实现只读导致路径字段完全不可用） -->
        <el-button v-if="isTauri" :icon="FolderOpened" @click="onPick" :loading="picking">
          {{ multiple ? $t('common.selectFiles') : $t('common.select') }}
        </el-button>
      </template>
    </el-input>
  </div>
</template>

<script setup lang="ts">
import { ref } from 'vue'
import { open } from '@tauri-apps/plugin-dialog'
import { isTauri } from '../api/stream'
import { FolderOpened } from '@element-plus/icons-vue'

const props = withDefaults(defineProps<{
  modelValue: string | number | boolean
  type?: 'file' | 'directory'
  multiple?: boolean
  placeholder?: string
  filters?: { name: string; extensions: string[] }[]
}>(), {
  type: 'file',
  multiple: false,
  placeholder: '',
  filters: () => [],
})

const emit = defineEmits<{
  'update:modelValue': [value: string | number | boolean]
}>()

const picking = ref(false)

async function onPick() {
  picking.value = true
  try {
    if (props.type === 'directory') {
      const selected = await open({
        directory: true,
        multiple: false,
        title: '选择目录',
      })
      if (selected && typeof selected === 'string') {
        emit('update:modelValue', selected)
      }
    } else {
      const selected = await open({
        directory: false,
        multiple: props.multiple,
        filters: props.filters.length > 0 ? props.filters : undefined,
        title: props.multiple ? '选择文件（可多选）' : '选择文件',
      })
      if (selected) {
        if (props.multiple && Array.isArray(selected)) {
          emit('update:modelValue', selected.join('\n'))
        } else if (typeof selected === 'string') {
          emit('update:modelValue', selected)
        }
      }
    }
  } catch (e) {
    console.error('[PathPicker] pick failed:', e)
  } finally {
    picking.value = false
  }
}
</script>

<style scoped>
.path-picker {
  width: 100%;
}

.path-picker-input :deep(.el-input__inner),
.path-picker-input :deep(.el-textarea__inner) {
  cursor: default;
}
</style>
