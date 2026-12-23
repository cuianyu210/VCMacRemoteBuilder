// Embedded into the main UI closure. Secrets exist only in this password field
// until an explicit Save/Test IPC call; never use browser storage for them.
const aiPresets = Object.freeze({
  openai: { protocol: 'chat', base: 'https://api.openai.com/v1' },
  claude: { protocol: 'messages', base: 'https://api.anthropic.com/v1' },
  deepseek: { protocol: 'chat', base: 'https://api.deepseek.com' },
  doubao: { protocol: 'chat', base: 'https://ark.cn-beijing.volces.com/api/v3' },
  custom: { protocol: 'chat', base: '' }
});
let aiSavedProfile = null, aiSettingsBusy = '', aiSettingsDirty = false, aiClearArmed = false;

function aiProfileIdentity(profile) {
  return [profile.provider, profile.protocol, profile.base.trim().replace(/\/+$/, '')].join('\n');
}
function aiProfileFields() {
  return { provider: $('aiProvider').value, protocol: $('aiProtocol').value,
    base: $('aiBase').value.trim(), model: $('aiModel').value.trim(), key: $('aiKey').value.trim() };
}
function aiSafeSettingsText(text) {
  const key = $('aiKey').value.trim();
  let safe = typeof text === 'string' ? text : '';
  if (key) safe = safe.split(key).join('[Key 已隐藏]');
  return safe.replace(/[\x00-\x08\x0b\x0c\x0e-\x1f\x7f]/g, '').slice(0, 1200);
}
function aiSettingsStatus(text, kind = '') {
  const target = $('aiSettingsStatus');
  target.textContent = aiSafeSettingsText(text);
  target.style.color = kind === 'error' ? '#ff9b98' : kind === 'ok' ? 'var(--green)' : '';
}
function aiSettingsLocked() {
  const busy = !!aiSettingsBusy;
  for (const id of ['aiProvider', 'aiProtocol', 'aiBase', 'aiModel', 'aiKey', 'aiSaveProfile', 'aiTestProfile', 'aiClearProfile']) $(id).disabled = busy;
  $('aiTestCancel').hidden = aiSettingsBusy !== 'test' && aiSettingsBusy !== 'cancelling';
  $('aiTestCancel').disabled = aiSettingsBusy === 'cancelling';
  $('aiTestCancel').textContent = aiSettingsBusy === 'cancelling' ? '正在停止…' : '停止测试';
  $('aiSaveProfile').textContent = aiSettingsBusy === 'save' ? '正在保存…' : '保存';
  $('aiTestProfile').textContent = aiSettingsBusy === 'test' ? '正在测试…' : '测试连接';
  $('aiClearProfile').textContent = aiClearArmed ? '确认清除' : '清除配置';
}
function aiResetClear() { aiClearArmed = false; aiSettingsLocked(); }
function aiKeyHint() {
  const fields = aiProfileFields();
  const keeps = aiSavedProfile?.hasKey && aiProfileIdentity(fields) === aiProfileIdentity(aiSavedProfile);
  $('aiKey').placeholder = keeps ? '已加密保存；留空沿用，输入则替换' : '输入此接口的 API Key';
  $('aiKeyHint').textContent = keeps ? '当前接口已有加密保存的 Key。更换提供商、协议或地址后必须重新输入。' : '换站不带旧 Key：请为当前接口重新输入，使用 Windows 当前用户加密保存。';
  let local = false;
  try { const url = new URL(fields.base); local = url.protocol === 'http:'; } catch {}
  $('aiTrustHint').textContent = local ? '当前为 HTTP：仅允许 localhost 或回环 IP。普通中转站请使用 HTTPS。' : '仅连接你信任的服务。远程地址必须使用 HTTPS，本机回环网关可用 HTTP；不会跟随接口重定向。';
}
function aiFillProfile() {
  const p = aiSavedProfile || { provider: 'custom', protocol: 'chat', base: '', model: '' };
  $('aiProvider').value = Object.hasOwn(aiPresets, p.provider) ? p.provider : 'custom';
  $('aiProtocol').value = ['chat', 'responses', 'messages'].includes(p.protocol) ? p.protocol : 'chat';
  $('aiBase').value = p.base || '';
  $('aiModel').value = p.model || '';
  $('aiKey').value = '';
  aiSettingsDirty = false; aiClearArmed = false;
  aiKeyHint(); aiSettingsLocked();
}
function aiSettingsOpen() {
  if (!$('aiModal').open) {
    aiFillProfile();
    aiSettingsStatus(aiSettingsBusy ? '上一条请求还在结束，请稍等。' : aiSavedProfile ? '配置已保存在本机。Key 不会回显。' : '填好后可以先测一下连接。');
    $('aiModal').showModal();
  }
}
function aiSettingsValidated() {
  const p = aiProfileFields();
  if (!Object.hasOwn(aiPresets, p.provider) || !['chat', 'responses', 'messages'].includes(p.protocol)) throw Error('请选择正确的提供商和协议。');
  let url;
  try { url = new URL(p.base); } catch { throw Error('API 地址需要是完整网址，例如 https://your-relay.example/v1。'); }
  if (url.username || url.password || url.search || url.hash) throw Error('API 地址不能带账号、密码、查询参数或片段。');
  const host = url.hostname.toLowerCase();
  const loopback = host === 'localhost' || host === '[::1]' || /^127\.(?:\d{1,3}\.){2}\d{1,3}$/.test(host);
  if (url.protocol !== 'https:' && !(url.protocol === 'http:' && loopback)) throw Error('远程接口需要 HTTPS，只有本机回环地址允许 HTTP。');
  if (!p.model || /[\x00-\x1f\x7f]/.test(p.model)) throw Error('请填写此站点支持的模型 ID。');
  const keeps = aiSavedProfile?.hasKey && aiProfileIdentity(p) === aiProfileIdentity(aiSavedProfile);
  if (!p.key && !keeps) throw Error('当前接口还没有 Key，请重新输入后再试。');
  if (p.key && /[^\x21-\x7e]/.test(p.key)) throw Error('Key 中不能包含空格、换行或非 ASCII 字符。');
  return p;
}
function aiSubmitProfile(op) {
  if (aiSettingsBusy) return;
  try {
    const profile = aiSettingsValidated();
    aiResetClear();
    aiSettingsBusy = op === 'aiSave' ? 'save' : 'test'; aiSettingsLocked();
    aiSettingsStatus(op === 'aiSave' ? '正在加密保存到本机…' : '正在向所选接口发送测试请求，你可以随时停止。');
    post(op, { profile });
  } catch (error) { aiSettingsStatus(error.message, 'error'); }
}
function aiSettingsReceive(m) {
  if (m.op === 'aiProfile') {
    aiSavedProfile = m.profile ? { provider: m.profile.provider, protocol: m.profile.protocol,
      base: m.profile.base, model: m.profile.model, hasKey: m.profile.hasKey === true } : null;
    if (m.saved || m.cleared || (!aiSettingsDirty && !aiSettingsBusy)) aiFillProfile();
    if (m.saved || m.cleared) {
      aiSettingsBusy = ''; $('aiKey').value = ''; aiSettingsLocked();
      aiSettingsStatus(m.cleared ? '本机接入配置已清除，手动构建不受影响。' : '保存好了，下次打开可以接着用。', 'ok');
    }
  } else if (m.op === 'aiTested') {
    aiSettingsBusy = ''; aiSettingsLocked();
    aiSettingsStatus(m.text || (m.ok ? '连接通了，模型也返回了文字。' : '测试未完成，请检查设置。'), m.ok ? 'ok' : 'error');
  } else if (m.op === 'aiSettingsError') {
    aiSettingsBusy = ''; aiSettingsLocked();
    aiSettingsStatus(m.text || '这次操作没有完成，请重试。', 'error');
  }
}
for (const id of ['aiBase', 'aiProtocol']) $(id).addEventListener('input', () => {
  $('aiKey').value = ''; aiSettingsDirty = true; aiResetClear(); aiKeyHint();
  aiSettingsStatus('接口变了，请重新输入对应的 Key；不会带上旧 Key。');
});
$('aiProvider').addEventListener('change', () => {
  const p = aiPresets[$('aiProvider').value];
  $('aiProtocol').value = p.protocol; $('aiBase').value = p.base; $('aiModel').value = ''; $('aiKey').value = '';
  aiSettingsDirty = true; aiResetClear(); aiKeyHint();
  aiSettingsStatus('预设已填入。请确认地址，再填写模型 ID 和此接口的 Key。');
});
for (const id of ['aiModel', 'aiKey']) $(id).addEventListener('input', () => { aiSettingsDirty = true; aiResetClear(); });
$('aiSettingsForm').addEventListener('submit', e => { e.preventDefault(); aiSubmitProfile('aiSave'); });
$('aiTestProfile').addEventListener('click', () => aiSubmitProfile('aiTest'));
$('aiTestCancel').addEventListener('click', () => {
  if (aiSettingsBusy !== 'test') return;
  aiSettingsBusy = 'cancelling'; aiSettingsLocked(); aiSettingsStatus('正在停止测试请求…'); post('aiCancel');
});
$('aiClearProfile').addEventListener('click', () => {
  if (aiSettingsBusy) return;
  if (!aiClearArmed) {
    aiClearArmed = true; aiSettingsLocked(); aiSettingsStatus('再点一次“确认清除”会移除本机接入配置和 Key，原有构建配置不变。');
  } else {
    aiSettingsBusy = 'clear'; aiSettingsLocked(); aiSettingsStatus('正在清除本机接入配置…'); post('aiClear', {confirmed:true});
  }
});
function aiSettingsClose() {
  if (aiSettingsBusy === 'test') { aiSettingsBusy = 'cancelling'; post('aiCancel'); }
  $('aiKey').value = ''; aiClearArmed = false; aiSettingsLocked(); $('aiModal').close();
}
$('aiSettingsClose').addEventListener('click', aiSettingsClose);
$('aiModal').addEventListener('cancel', e => { e.preventDefault(); aiSettingsClose(); });
