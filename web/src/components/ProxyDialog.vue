<script setup lang="ts">
import { computed, reactive, ref, watch } from 'vue';
import { MessagePlugin } from 'tdesign-vue-next';
import { state } from '@/stores/app';
import type { ProxyConfig, ProxyType } from '@/types';

const props = defineProps<{
  visible: boolean;
  proxy: ProxyConfig | null;
  saving?: boolean;
  usedNames?: string[];
}>();

const emit = defineEmits<{
  (event: 'update:visible', value: boolean): void;
  (event: 'save', value: ProxyConfig): void;
}>();

const typeOptions = [
  { label: 'TCP（端口转发）', value: 'tcp' },
  { label: 'UDP（端口转发）', value: 'udp' },
  { label: 'HTTP（域名访问）', value: 'http' },
  { label: 'HTTPS（域名访问）', value: 'https' },
  { label: 'STCP（安全 TCP）', value: 'stcp' },
  { label: 'XTCP（P2P  TCP）', value: 'xtcp' },
  { label: 'SUDP（安全 UDP）', value: 'sudp' }
];

const isEdit = computed(() => !!props.proxy);
const isPortType = computed(() => form.type === 'tcp' || form.type === 'udp');

function newId() {
  if (typeof crypto !== 'undefined' && 'randomUUID' in crypto) return crypto.randomUUID().replace(/-/g, '');
  return `p${Date.now().toString(36)}${Math.random().toString(36).slice(2, 8)}`;
}

function blank(): ProxyConfig {
  return {
    id: newId(),
    name: '',
    type: 'tcp',
    serverAddr: state.server.addr,
    serverPort: state.server.port || 7000,
    token: state.server.token,
    localIp: '127.0.0.1',
    localPort: 0,
    remotePort: null,
    customDomains: [],
    subdomain: null,
    secretKey: null,
    remark: null,
    enabled: true
  };
}

const form = reactive<ProxyConfig>(blank());
const portText = ref('');
const serverPortText = ref('');
const remotePortText = ref('');
const domainsText = ref('');
const errors = reactive<Record<string, string>>({});

function reset() {
  Object.keys(errors).forEach((key) => delete errors[key]);

  const source = props.proxy ? props.proxy : blank();
  Object.assign(form, {
    ...source,
    customDomains: [...(source.customDomains ?? [])]
  });

  portText.value = source.localPort ? String(source.localPort) : '';
  serverPortText.value = source.serverPort ? String(source.serverPort) : '7000';
  remotePortText.value = source.remotePort ? String(source.remotePort) : '';
  domainsText.value = (source.customDomains ?? []).join(', ');
}

watch(
  () => props.visible,
  (visible) => {
    if (visible) reset();
  }
);

watch(
  () => form.type,
  (type, previous) => {
    if (type === previous) return;
    const autoNames = new Set(['', `${previous}`, `${previous}-local`]);
    if (form.localPort) autoNames.add(`${previous}-${form.localPort}`);
    if (autoNames.has(form.name) || !form.name) {
      form.name = form.localPort ? `${type}-${form.localPort}` : type;
    }
  }
);

function close() {
  emit('update:visible', false);
}

function parsePort(value: string): number | null {
  const number = Number(value);
  if (!Number.isFinite(number) || number < 1 || number > 65535) return null;
  return Math.floor(number);
}

function validate(): ProxyConfig | null {
  Object.keys(errors).forEach((key) => delete errors[key]);

  if (!form.name.trim()) errors.name = '请填写代理名称';
  else if (!/^[A-Za-z0-9_.-]+$/.test(form.name.trim()))
    errors.name = '只能包含字母、数字、下划线、点和短横线';
  else if ((props.usedNames ?? []).some((name) => name.toLowerCase() === form.name.trim().toLowerCase()))
    errors.name = '该名称已存在，请换一个';

  if (!form.serverAddr.trim()) errors.serverAddr = '请填写 frps 服务地址';
  else if (/\s/.test(form.serverAddr)) errors.serverAddr = '服务地址中不能包含空格';

  const serverPort = parsePort(serverPortText.value);
  if (!serverPort) errors.serverPort = '服务端口必须在 1 - 65535 之间';

  if (!form.localIp.trim()) errors.localIp = '请填写本地 IP';
  else if (/\s/.test(form.localIp)) errors.localIp = 'IP 中不能包含空格';

  const localPort = parsePort(portText.value);
  if (!localPort) errors.localPort = '本地端口需在 1 - 65535 之间';

  let remotePort: number | null = null;
  if (form.type === 'tcp' || form.type === 'udp') {
    remotePort = parsePort(remotePortText.value);
    if (!remotePort) errors.remotePort = '远程端口需在 1 - 65535 之间';
  }

  const domains = domainsText.value
    .split(/[,，\s]+/)
    .map((item) => item.trim())
    .filter(Boolean);

  if (form.type === 'http' || form.type === 'https') {
    if (!domains.length && !form.subdomain?.trim()) {
      errors.domains = '请填写自定义域名或子域名';
    }
    const domainPattern = /^[A-Za-z0-9*.-]+$/;
    if (domains.some((domain) => !domainPattern.test(domain) || !domain.includes('.'))) {
      errors.domains = '域名格式不正确，例如 www.test.com';
    }
    if (form.subdomain?.trim() && !/^[A-Za-z0-9-]+$/.test(form.subdomain.trim())) {
      errors.subdomain = '子域名只能包含字母、数字和短横线';
    }
  }

  if (Object.keys(errors).length) {
    MessagePlugin.warning('请检查表单填写');
    return null;
  }

  return {
    ...form,
    name: form.name.trim(),
    serverAddr: form.serverAddr.trim(),
    serverPort: serverPort as number,
    token: form.token.trim(),
    localIp: form.localIp.trim(),
    localPort: localPort as number,
    remotePort,
    customDomains: form.type === 'http' || form.type === 'https' ? domains : [],
    subdomain: form.subdomain?.trim() || null,
    secretKey: form.secretKey?.trim() || null,
    remark: form.remark?.trim() || null,
    enabled: !!form.enabled
  };
}

function submit() {
  const result = validate();
  if (!result) return;
  emit('save', result);
}
</script>

<template>
  <t-dialog
    :visible="visible"
    :footer="false"
    :close-on-overlay-click="false"
    placement="center"
    width="560px"
    class="proxy-dialog"
    @close="close"
    @update:visible="(value: boolean) => emit('update:visible', value)"
  >
    <template #header>
      <div class="dialog-head">
        <div class="dialog-title">{{ isEdit ? '编辑代理' : '新建代理' }}</div>
        <div class="dialog-sub">配置内网服务的映射规则，保存后立即生效</div>
      </div>
    </template>

    <div class="form-grid">
      <div class="form-item">
        <label>代理名称</label>
        <t-input
          v-model="form.name"
          placeholder="例如 tcp-3306"
          :status="errors.name ? 'error' : undefined"
          :tips="errors.name"
        />
      </div>

      <div class="form-item">
        <label>代理类型</label>
        <t-select v-model="form.type" :options="typeOptions" />
      </div>

      <div class="form-row span-2 server-row">
        <div class="form-item">
          <label>服务地址</label>
          <t-input
            v-model="form.serverAddr"
            placeholder="例如 127.0.0.1"
            :status="errors.serverAddr ? 'error' : undefined"
            :tips="errors.serverAddr"
          />
        </div>
        <div class="form-item">
          <label>服务端口</label>
          <t-input
            v-model="serverPortText"
            placeholder="7000"
            :status="errors.serverPort ? 'error' : undefined"
            :tips="errors.serverPort"
          />
        </div>
        <div class="form-item">
          <label>Token</label>
          <t-input
            v-model="form.token"
            type="password"
            placeholder="服务端 Token（可选）"
          />
        </div>
      </div>

      <div class="form-row span-2" :class="isPortType ? 'cols-3' : 'cols-2'">
        <div class="form-item">
          <label>本地 IP</label>
          <t-input
            v-model="form.localIp"
            placeholder="127.0.0.1"
            :status="errors.localIp ? 'error' : undefined"
            :tips="errors.localIp"
          />
        </div>

        <div class="form-item">
          <label>本地端口</label>
          <t-input
            v-model="portText"
            placeholder="例如 3306"
            :status="errors.localPort ? 'error' : undefined"
            :tips="errors.localPort"
          />
        </div>

        <div v-if="isPortType" class="form-item">
          <label>远程端口</label>
          <t-input
            v-model="remotePortText"
            placeholder="例如 13307"
            :status="errors.remotePort ? 'error' : undefined"
            :tips="errors.remotePort"
          />
        </div>
      </div>

      <template v-if="form.type === 'http' || form.type === 'https'">
        <div class="form-row span-2 cols-2">
          <div class="form-item">
            <label>自定义域名</label>
            <t-input
              v-model="domainsText"
              placeholder="多个域名用逗号分隔，例如 www.test.com, api.test.com"
              :status="errors.domains ? 'error' : undefined"
              :tips="errors.domains"
            />
          </div>
          <div class="form-item">
            <label>子域名（可选）</label>
            <t-input
              v-model="form.subdomain"
              placeholder="需服务端配置 subdomain_host"
              :status="errors.subdomain ? 'error' : undefined"
              :tips="errors.subdomain"
            />
          </div>
        </div>
      </template>

      <template v-else-if="form.type === 'stcp' || form.type === 'xtcp' || form.type === 'sudp'">
        <div class="form-item span-2">
          <label>访问密钥（可选）</label>
          <t-input
            v-model="form.secretKey"
            placeholder="客户端与访问端需保持一致"
          />
        </div>
      </template>

      <div class="enabled-row span-2">
        <t-switch v-model="form.enabled" size="small" />
        <span>创建后立即启用该代理</span>
      </div>
    </div>

    <div class="dialog-footer">
      <t-button variant="outline" @click="close">取消</t-button>
      <t-button theme="primary" :loading="saving" @click="submit">保存</t-button>
    </div>
  </t-dialog>
</template>

<style scoped>
.proxy-dialog :deep(.t-dialog__body) {
  max-height: calc(100vh - 240px);
  overflow-y: auto;
}

.dialog-head {
  padding-bottom: 2px;
}

.dialog-title {
  font-size: 17px;
  font-weight: 600;
  color: var(--text-1);
}

.dialog-sub {
  margin-top: 4px;
  font-size: 12.5px;
  color: var(--text-3);
}

.form-grid {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 14px 16px;
  padding-top: 6px;
}

.span-2 {
  grid-column: span 2;
}

.form-row {
  display: grid;
  gap: 16px;
  min-width: 0;
}

.form-row.cols-2 {
  grid-template-columns: repeat(2, minmax(0, 1fr));
}

.form-row.cols-3 {
  grid-template-columns: repeat(3, minmax(0, 1fr));
}

.server-row {
  grid-template-columns: minmax(0, 1fr) 96px minmax(0, 1fr);
}

.form-item {
  display: flex;
  flex-direction: column;
  gap: 6px;
  min-width: 0;
}

.form-item label {
  font-size: 12.5px;
  color: var(--text-2);
}

.enabled-row {
  display: flex;
  align-items: center;
  gap: 9px;
  padding: 2px 0;
  font-size: 12.5px;
  color: var(--text-2);
}

.dialog-footer {
  display: flex;
  justify-content: flex-end;
  gap: 10px;
  margin-top: 20px;
  padding-top: 16px;
  border-top: 1px solid #f0f2f5;
}

.proxy-dialog :deep(.t-input),
.proxy-dialog :deep(.t-select) {
  width: 100%;
}
</style>
