<script setup lang="ts">
import { h } from 'vue';
import { DialogPlugin, MessagePlugin } from 'tdesign-vue-next';
import {
  CloudDownloadIcon,
  InfoCircleIcon,
  InternetIcon,
  LogoGithubIcon,
  MailIcon,
  SettingIcon
} from 'tdesign-icons-vue-next';
import { api, isHttpMode } from '@/api/bridge';
import {
  checkAppUpdate,
  downloadAppUpdate,
  installAppUpdate,
  state
} from '@/stores/app';
import logoUrl from '@/assets/frpui.svg';

const links = [
  {
    label: 'FrpUI 项目主页',
    desc: 'ifeng369/frpui · GitHub',
    icon: LogoGithubIcon,
    url: 'https://github.com/ifeng369/frpui'
  },
  {
    label: 'frp 项目主页',
    desc: 'fatedier/frp · GitHub',
    icon: LogoGithubIcon,
    url: 'https://github.com/fatedier/frp'
  },
  {
    label: '官方文档',
    desc: 'gofrp.org · 配置与使用说明',
    icon: InfoCircleIcon,
    url: 'https://gofrp.org'
  },
  {
    label: '问题反馈',
    desc: '提交 issue 或建议',
    icon: MailIcon,
    url: 'https://github.com/fatedier/frp/issues'
  }
];

const features = [
  {
    icon: InternetIcon,
    title: '内网穿透',
    desc: 'TCP / UDP / HTTP / HTTPS 等多种代理类型，图形化配置即时生效。'
  },
  {
    icon: CloudDownloadIcon,
    title: '版本管理',
    desc: '内置 frpc 版本列表，一键下载、切换和更新，自动生成对应格式的配置。'
  },
  {
    icon: SettingIcon,
    title: '轻量可靠',
    desc: 'Tauri 2 + TDesign 构建的轻量桌面应用，配置与日志全部保存在本地。'
  }
];

function open(url: string) {
  void api.openExternal(url);
}

function checkUpdate() {
  void checkAppUpdate(true);
}

function downloadUpdate() {
  void downloadAppUpdate();
}

function installUpdate() {
  void installAppUpdate();
}

async function showUpdateLog() {
  try {
    const result = await api.appUpdateLog();
    let logDialog: { destroy(): void } | null = null;
    logDialog = DialogPlugin.alert({
      header: '更新日志',
      width: '780px',
      placement: 'center',
      onConfirm: () => logDialog?.destroy(),
      onClose: () => logDialog?.destroy(),
      body: () =>
        h(
          'div',
          {
            class: 'update-log-wrap',
            style: { width: '100%', maxWidth: '860px', overflow: 'hidden' }
          },
          [
            h(
              'div',
              {
                class: 'update-log-path',
                style: { marginBottom: '8px', color: '#5b6473', fontSize: '12px', wordBreak: 'break-all' }
              },
              result.path
            ),
            h(
              'pre',
              {
                class: 'update-log',
                style: {
                  maxHeight: '55vh',
                  maxWidth: '100%',
                  boxSizing: 'border-box',
                  overflow: 'auto',
                  margin: '0',
                  padding: '12px',
                  borderRadius: '8px',
                  background: '#0f172a',
                  color: '#dbe4ff',
                  fontSize: '12px',
                  lineHeight: '1.65',
                  whiteSpace: 'pre-wrap',
                  overflowWrap: 'anywhere',
                  wordBreak: 'break-word',
                  tabSize: '4'
                }
              },
              result.content || '暂无更新日志'
            )
          ]
        ),
      confirmBtn: '关闭',
      theme: 'info'
    });
  } catch (error) {
    MessagePlugin.error({ content: `读取更新日志失败：${String(error)}`, duration: 6000 });
  }
}
</script>

<template>
  <section class="about-view">
    <div class="about-hero card">
      <img class="about-logo" :src="logoUrl" alt="FrpUI" draggable="false" />
      <div class="about-title">FrpUI</div>
      <div class="about-version">v{{ state.info?.version ?? '1.0.0' }} · Windows</div>
      <div class="about-actions">
        <t-button
          class="update-button"
          variant="outline"
          size="small"
          :loading="state.appUpdateChecking"
          @click="checkUpdate"
        >
          检查更新
        </t-button>
        <t-button
          class="update-log-button"
          variant="text"
          theme="primary"
          size="small"
          @click="showUpdateLog"
        >
          更新日志
        </t-button>
      </div>
      <p class="about-desc">
        FrpUI 是一个基于 frp 的可视化内网穿透客户端，帮助你用最简单的方式把本地服务安全地暴露到公网。
      </p>
      <div class="about-tags">
        <span>Vue 3</span>
        <span>TDesign</span>
        <span>Tauri 2</span>
        <span>Rust</span>
      </div>
    </div>

    <div v-if="state.appUpdate?.hasUpdate && state.appUpdate.release" class="update-card card">
      <div class="update-main">
        <div class="update-badge">NEW</div>
        <div class="update-text">
          <div class="update-title">发现新版本 v{{ state.appUpdate.release.version }}</div>
          <div class="update-notes">
            {{ state.appUpdate.release.notes || '包含功能优化和问题修复，建议更新。' }}
          </div>
        </div>
      </div>
      <div class="update-actions">
        <t-progress
          v-if="state.appUpdateProgress && state.appUpdateProgress.phase === 'downloading'"
          class="update-progress"
          theme="line"
          :percentage="state.appUpdateProgress.percent"
        />
        <t-button
          v-if="!state.appUpdatePath"
          theme="primary"
          size="small"
          :loading="state.appUpdateProgress?.phase === 'downloading'"
          @click="downloadUpdate"
        >
          下载更新
        </t-button>
        <t-button v-else theme="primary" size="small" @click="installUpdate">
          {{ isHttpMode ? '立即安装' : '重启并安装' }}
        </t-button>
      </div>
    </div>

    <div class="feature-grid">
      <div v-for="feature in features" :key="feature.title" class="feature-card card">
        <div class="feature-icon">
          <component :is="feature.icon" />
        </div>
        <div class="feature-title">{{ feature.title }}</div>
        <div class="feature-desc">{{ feature.desc }}</div>
      </div>
    </div>

    <div class="card links-card">
      <div class="links-title">相关链接</div>
      <div class="link-list">
        <button v-for="link in links" :key="link.label" class="link-item" type="button" @click="open(link.url)">
          <span class="link-icon"><component :is="link.icon" /></span>
          <span class="link-text">
            <span class="link-label">{{ link.label }}</span>
            <span class="link-desc">{{ link.desc }}</span>
          </span>
          <span class="link-arrow">→</span>
        </button>
      </div>
    </div>

    <div class="about-foot">
      frpc 版权归 fatedier/frp 项目所有
    </div>
  </section>
</template>

<style scoped>
.about-view {
  display: flex;
  flex-direction: column;
  gap: 14px;
  padding-bottom: 6px;
}

.about-hero {
  display: flex;
  flex-direction: column;
  align-items: center;
  padding: 30px 24px 24px;
  text-align: center;
  background: linear-gradient(180deg, #f8faff 0%, #ffffff 70%);
}

.about-logo {
  width: 76px;
  height: 76px;
  border-radius: 50%;
  box-shadow: 0 10px 24px rgba(24, 144, 255, 0.22);
}

.update-button {
  margin-top: 12px;
}

.about-actions {
  display: flex;
  flex-direction: column;
  align-items: center;
}

.update-card {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 16px;
  padding: 16px 20px;
  border-color: #cfe0ff;
  background: linear-gradient(180deg, #f5f9ff 0%, #ffffff 100%);
}

.update-main {
  min-width: 0;
  display: flex;
  align-items: flex-start;
  gap: 12px;
}

.update-badge {
  flex: none;
  margin-top: 1px;
  padding: 2px 8px;
  border-radius: 20px;
  background: var(--brand);
  color: #fff;
  font-size: 10.5px;
  font-weight: 700;
  letter-spacing: 0.4px;
}

.update-title {
  color: var(--text-1);
  font-size: 13.5px;
  font-weight: 600;
}

.update-notes {
  margin-top: 5px;
  max-height: 72px;
  overflow: auto;
  color: var(--text-2);
  font-size: 12px;
  line-height: 1.7;
  white-space: pre-wrap;
}

.update-actions {
  flex: none;
  display: flex;
  align-items: center;
  gap: 12px;
}

.nas-update-tip {
  color: #5b6473;
  font-size: 12px;
  white-space: nowrap;
}

.update-progress {
  width: 130px;
}

.about-title {
  margin-top: 14px;
  font-size: 22px;
  font-weight: 700;
  color: var(--text-1);
}

.about-version {
  margin-top: 5px;
  color: var(--text-3);
  font-size: 12px;
}

.about-desc {
  max-width: 520px;
  margin: 14px 0 0;
  color: var(--text-2);
  font-size: 13px;
  line-height: 1.8;
}

.about-tags {
  display: flex;
  flex-wrap: wrap;
  justify-content: center;
  gap: 7px;
  margin-top: 16px;
}

.about-tags span {
  padding: 3px 10px;
  border-radius: 20px;
  background: var(--brand-soft);
  color: var(--brand);
  font-size: 11.5px;
}

.feature-grid {
  display: grid;
  grid-template-columns: repeat(3, minmax(0, 1fr));
  gap: 14px;
}

.feature-card {
  padding: 18px;
}

.feature-icon {
  width: 38px;
  height: 38px;
  display: grid;
  place-items: center;
  border-radius: 11px;
  background: var(--brand-soft);
  color: var(--brand);
  font-size: 19px;
  margin-bottom: 11px;
}

.feature-title {
  font-size: 13.5px;
  font-weight: 600;
  color: var(--text-1);
}

.feature-desc {
  margin-top: 6px;
  color: var(--text-3);
  font-size: 11.5px;
  line-height: 1.7;
}

.links-card {
  padding: 17px 20px;
}

.links-title {
  margin-bottom: 8px;
  font-size: 15px;
  font-weight: 600;
}

.link-list {
  display: flex;
  flex-direction: column;
}

.link-item {
  display: flex;
  align-items: center;
  gap: 12px;
  padding: 11px 8px;
  border: none;
  border-bottom: 1px solid #f2f4f8;
  border-radius: 8px;
  background: transparent;
  text-align: left;
  cursor: pointer;
  transition: background 0.15s;
}

.link-item:last-child {
  border-bottom: none;
}

.link-item:hover {
  background: #f8faff;
}

.link-icon {
  width: 34px;
  height: 34px;
  flex: none;
  display: grid;
  place-items: center;
  border-radius: 9px;
  background: var(--brand-soft);
  color: var(--brand);
  font-size: 17px;
}

.link-text {
  flex: 1;
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.link-label {
  font-size: 13px;
  color: var(--text-1);
}

.link-desc {
  font-size: 11.5px;
  color: var(--text-3);
}

.link-arrow {
  color: #a9bcff;
  font-size: 16px;
}

.about-foot {
  padding: 4px 0 8px;
  text-align: center;
  color: var(--text-3);
  font-size: 11.5px;
}


.update-log-button {
  margin-top: 5px;
  color: #2f54eb;
}

.update-log-wrap {
  width: 100%;
  max-width: 860px;
  overflow: hidden;
}

.update-log-path {
  margin-bottom: 8px;
  color: #5b6473;
  font-size: 12px;
  word-break: break-all;
}

.update-log {
  max-height: 55vh;
  max-width: 100%;
  box-sizing: border-box;
  overflow: auto;
  margin: 0;
  padding: 12px;
  border-radius: 8px;
  background: #0f172a;
  color: #dbe4ff;
  font-size: 12px;
  line-height: 1.65;
  white-space: pre-wrap;
  overflow-wrap: anywhere;
  word-break: break-word;
  tab-size: 4;
}
</style>
