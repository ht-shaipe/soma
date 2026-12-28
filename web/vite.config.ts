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
      // 成片/素材等静态文件由后端静态路由提供（/storage/...），
      // 不代理的话 Vite 会回退到 index.html（427B），视频播放器加载失败
      '/storage': {
        target: 'http://localhost:8090',
        changeOrigin: true,
      },
    },
  },
})
