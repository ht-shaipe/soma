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
<<<<<<< HEAD
      // 静态资源（音视频/图片）必须代理：否则 /storage/* 会被 SPA fallback 返回 index.html，
      // 导致任务详情的音频、视频预览无法播放
=======
      // 成片/素材等静态文件由后端静态路由提供（/storage/...），
      // 不代理的话 Vite 会回退到 index.html（427B），视频播放器加载失败
>>>>>>> 89a649c17cd1026e331d4751232adb0706d7da20
      '/storage': {
        target: 'http://localhost:8090',
        changeOrigin: true,
      },
    },
  },
})
