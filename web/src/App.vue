<script setup lang="ts">
import { nextTick, onMounted } from 'vue';
import TitleBar from '@/components/TitleBar.vue';
import SideNav from '@/components/SideNav.vue';
import TunnelView from '@/views/TunnelView.vue';
import FrpsView from '@/views/FrpsView.vue';
import ModeTabs from '@/components/ModeTabs.vue';
import SettingsView from '@/views/SettingsView.vue';
import AboutView from '@/views/AboutView.vue';
import LogDrawer from '@/components/LogDrawer.vue';
import TrayMenu from '@/components/TrayMenu.vue';
import { initApp, state } from '@/stores/app';
import { isTauri, notify } from '@/api/bridge';

const trayMode = new URLSearchParams(window.location.search).get('view') === 'tray';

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
          <div v-if="state.page === 'tunnel'">
            <ModeTabs v-if="state.enabledModes.frpc && state.enabledModes.frps" />
            <TunnelView v-if="state.mode === 'frpc'" />
            <FrpsView v-else />
          </div>
          <SettingsView v-else-if="state.page === 'settings'" />
          <AboutView v-else />
        </div>
      </div>
    </div>

    <LogDrawer />
  </div>
</template>
