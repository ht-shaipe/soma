import { createRouter, createWebHistory } from 'vue-router'

const router = createRouter({
  history: createWebHistory(),
  routes: [
    {
      path: '/',
      name: 'home',
      component: () => import('@/views/HomeView.vue'),
      meta: { titleKey: 'nav.home', subtitleKey: 'app.subtitle' },
    },
    {
      path: '/toolbox',
      name: 'toolbox',
      component: () => import('@/views/ToolboxView.vue'),
      meta: { titleKey: 'nav.toolbox', subtitleKey: 'toolbox.subtitle' },
    },
    // 工作台已并入工具箱：旧地址重定向，避免书签/历史链接白屏
    { path: '/workbench', redirect: '/toolbox' },
    {
      path: '/image-story',
      name: 'image-story',
      component: () => import('@/views/ImageStoryView.vue'),
      meta: { titleKey: 'nav.imageStory', subtitleKey: 'imageStory.subtitle' },
    },
    {
      path: '/video-mix',
      name: 'video-mix',
      component: () => import('@/views/VideoMixView.vue'),
      meta: { titleKey: 'nav.videoMix', subtitleKey: 'videoMix.subtitle' },
    },
    {
      path: '/adwork',
      name: 'adwork',
      component: () => import('@/views/AdWorkView.vue'),
      meta: { titleKey: 'nav.adWork', subtitleKey: 'adWork.subtitle' },
    },
    {
      // 分镜台（M2）：query 传 project_id；静态路径需在 /adwork/:id 之前注册
      path: '/adwork/storyboard',
      name: 'adwork-storyboard',
      component: () => import('@/views/AdStoryboardView.vue'),
      meta: { titleKey: 'nav.adWork', subtitleKey: 'adStoryboard.subtitle' },
    },
    {
      path: '/adwork/templates',
      name: 'adwork-templates',
      component: () => import('@/views/AdTemplateView.vue'),
      meta: { titleKey: 'nav.templates', subtitleKey: 'adWork.templatesSubtitle' },
    },
    {
      path: '/adwork/config',
      name: 'adwork-config',
      component: () => import('@/views/AdConfigView.vue'),
      meta: { titleKey: 'nav.configCenter', subtitleKey: 'adWork.configSubtitle' },
    },
    {
      path: '/adwork/:id',
      name: 'adwork-collect',
      component: () => import('@/views/AdCollectView.vue'),
      meta: { titleKey: 'nav.adWork', subtitleKey: 'adWork.collectSubtitle' },
    },
    {
      path: '/tasks',
      name: 'tasks',
      component: () => import('@/views/TasksView.vue'),
      meta: { titleKey: 'nav.tasks', subtitleKey: 'task.subtitle' },
    },
    {
      path: '/settings',
      name: 'settings',
      component: () => import('@/views/SettingsView.vue'),
      meta: { titleKey: 'nav.settings', subtitleKey: 'settings.subtitle' },
    },
  ],
})

export default router
