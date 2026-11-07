import { defineConfig } from 'vite'
import vue from '@vitejs/plugin-vue'
import { resolve } from 'path'

export default defineConfig({
  plugins: [vue()],
  resolve: {
    alias: {
      '@': resolve(__dirname, 'src'),
    },
  },
  server: {
    port: 5273,
    proxy: {
      '/api': {
        target: 'http://localhost:8090',
        changeOrigin: true,
      },
      // 静态资源（音视频/图片）必须代理：否则 /storage/* 会被 SPA fallback 返回 index.html，
      // 导致任务详情的音频、视频预览无法播放
      '/storage': {
        target: 'http://localhost:8090',
        changeOrigin: true,
      },
    },
  },
})
