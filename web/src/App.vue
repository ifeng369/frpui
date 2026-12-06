<script setup lang="ts">
import { nextTick, onMounted } from 'vue';
import TitleBar from '@/components/TitleBar.vue';
import SideNav from '@/components/SideNav.vue';
import TunnelView from '@/views/TunnelView.vue';
import SettingsView from '@/views/SettingsView.vue';
import AboutView from '@/views/AboutView.vue';
import LogDrawer from '@/components/LogDrawer.vue';
import TrayMenu from '@/components/TrayMenu.vue';
import { initApp, state } from '@/stores/app';
import { isTauri, notify } from '@/api/bridge';

const trayMode = new URLSearchParams(window.location.search).get('view') === 'tray';
const edges = ['top', 'bottom', 'left', 'right', 'topleft', 'topright', 'bottomleft', 'bottomright'] as const;

function startResize(edge: (typeof edges)[number]) {
  notify('window.startResize', { edge });
}

function hideBoot() {
  const boot = document.getElementById('boot');
  if (!boot) return;
  boot.classList.add('boot-hide');
  window.setTimeout(() => boot.remove(), 220);
}

onMounted(() => {
  if (!trayMode) void initApp();
  nextTick(() =>
    requestAnimationFrame(() =>
      requestAnimationFrame(() => {
        hideBoot();
        if (!trayMode && isTauri) notify('window.show');
      })
    )
  );
});
</script>

<template>
  <TrayMenu v-if="trayMode" />

  <div v-else class="app-shell" :class="{ 'is-maximized': state.maximized }">
    <SideNav />
    <div class="main-col">
      <TitleBar />
      <div class="page-area">
        <div class="view-wrap">
          <TunnelView v-if="state.page === 'tunnel'" />
          <SettingsView v-else-if="state.page === 'settings'" />
          <AboutView v-else />
        </div>
      </div>
    </div>

    <div
      v-for="edge in edges"
      v-show="!state.maximized"
      :key="edge"
      class="resize-edge"
      :class="edge"
      @mousedown.prevent="startResize(edge)"
    ></div>

    <LogDrawer />
  </div>
</template>
