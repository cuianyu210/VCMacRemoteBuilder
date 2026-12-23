// Physical iOS deployment. Public IDs are hashes; hardware identifiers and
// provisioning documents stay on the Mac. No device command runs at import time.
const dvFs = require('node:fs');
const dvPath = require('node:path');
const dvOs = require('node:os');
const dvCrypto = require('node:crypto');
const dvSpawn = require('node:child_process').spawn;

function dvEnvironment() {
  const env = { ...process.env };
  for (const key of ['CC', 'CXX', 'AR', 'LD', 'RANLIB', 'SDKROOT', 'ARCHS', 'CFLAGS', 'CXXFLAGS', 'LDFLAGS', 'MACOSX_DEPLOYMENT_TARGET', 'IPHONEOS_DEPLOYMENT_TARGET']) delete env[key];
  if (!env.DEVELOPER_DIR && dvFs.existsSync('/Applications/Xcode.app/Contents/Developer')) env.DEVELOPER_DIR = '/Applications/Xcode.app/Contents/Developer';
  return env;
}
function dvRedact(text, secrets = []) {
  let value = String(text);
  for (const secret of secrets) if (typeof secret === 'string' && secret.length > 6) value = value.split(secret).join('[设备标识]').split(secret.toLowerCase()).join('[设备标识]').split(secret.toUpperCase()).join('[设备标识]');
  return value.replace(/\b[0-9A-Fa-f]{8}-[0-9A-Fa-f]{4}-[0-9A-Fa-f]{4}-[0-9A-Fa-f]{4}-[0-9A-Fa-f]{12}\b/g, '[设备标识]')
    .replace(/\b[0-9A-Fa-f]{8}-[0-9A-Fa-f]{16}\b/g, '[设备标识]').replace(/\b[0-9A-Fa-f]{40}\b/g, '[设备标识]');
}
function dvText(value, max = 100, secrets = []) {
  return dvRedact(typeof value === 'string' ? value : '', secrets).replace(/[\x00-\x1f\x7f]/g, ' ').trim().slice(0, max);
}
function dvPublicID(core, udid) {
  return 'ios-' + dvCrypto.createHash('sha256').update(core.toLowerCase() + '\0' + udid.toLowerCase()).digest('hex').slice(0, 24);
}
function dvNormalizeDevices(document) {
  const rows = document && document.result && document.result.devices;
  if (!Array.isArray(rows)) throw Error('Xcode 未返回可识别的设备列表，请确认完整 Xcode 与 devicectl 可用。');
  const result = [], seen = new Set();
  for (const row of rows) {
    const h = row.hardwareProperties || (row.properties && row.properties.hardware) || {};
    const d = row.deviceProperties || (row.properties && row.properties.device) || {};
    const c = row.connectionProperties || (row.properties && row.properties.connection) || {};
    const family = String(h.deviceType || '').toLowerCase(), platform = String(h.platform || '').toLowerCase();
    if (String(h.reality || '').toLowerCase() !== 'physical' || !['ios', 'ipados'].includes(platform) || !['iphone', 'ipad'].includes(family)) continue;
    const core = typeof row.identifier === 'string' ? row.identifier : '';
    const udid = typeof h.udid === 'string' ? h.udid : '';
    if (!/^[a-f0-9]{8}(?:-[a-f0-9]{4}){3}-[a-f0-9]{12}$/i.test(core) || !/^[a-f0-9-]{16,64}$/i.test(udid)) continue;
    const id = dvPublicID(core, udid);
    if (seen.has(id)) throw Error('设备列表出现重复身份；请刷新连接后重试。');
    seen.add(id);
    let detail = '已连接，可用于开发部署';
    if (c.pairingState !== 'paired') detail = '尚未配对或信任；请在 Mac 与设备上完成配对';
    else if (c.tunnelState !== 'connected') detail = '设备未连接；请检查 USB 或无线连接';
    else if (d.isLocked === true || d.isScreenLocked === true || d.screenLocked === true || d.lockState === 'locked') detail = '设备已锁定；请先解锁';
    else if (d.bootState !== 'booted') detail = '设备尚未启动完成';
    else if (d.developerModeStatus !== 'enabled') detail = '开发者模式未启用或尚未确认';
    else if (d.ddiServicesAvailable === false) detail = 'Xcode 设备支持尚未就绪；请先在 Xcode 中检查连接';
    const transport = c.transportType === 'wired' ? 'USB' : ['localNetwork', 'network', 'wireless'].includes(c.transportType) ? 'Wi-Fi' : '其他连接';
    const publicRow = { id, name: dvText(d.name, 100, [core, udid]) || (family === 'ipad' ? 'iPad' : 'iPhone'),
      model: dvText(h.marketingName || h.productType || h.deviceType, 100, [core, udid]), os: dvText(d.osVersionNumber, 32),
      available: detail === '已连接，可用于开发部署', detail, transport };
    result.push({ id, core, udid, family, public: publicRow });
  }
  return result.sort((a, b) => a.public.name.localeCompare(b.public.name) || a.id.localeCompare(b.id));
}
function dvFailure(raw, operation) {
  const text = String(raw).toLowerCase();
  let detail;
  if (/locked|unlock|passcode/.test(text)) detail = '设备已锁定，请解锁后重试';
  else if (/trust|pairing|unpaired|not paired/.test(text)) detail = '配对或信任尚未完成，请在 Mac 与设备上确认';
  else if (/developer mode|developermode/.test(text)) detail = '请先在设备上启用开发者模式';
  else if (/timeout|timed out/.test(text)) detail = '操作超时，请检查设备连接';
  else if (/not found|disconnected|not connected|unavailable|connection/.test(text)) detail = '设备已断开或不可用，请刷新列表后重新选择';
  else if (/disk image|ddi|device support/.test(text)) detail = '当前 Xcode 的设备支持尚未就绪，请先在 Xcode 中检查';
  else if (/sign|provision|certificate|entitlement|integrity/.test(text)) detail = '开发签名或描述文件未通过设备验证，请检查项目签名设置';
  else if (/already running/.test(text)) detail = '应用可能已经运行；本工具不会强制结束旧进程';
  else detail = 'Apple 工具未确认成功，请在 Xcode 中检查所选设备状态后重试';
  return Error(operation + '失败：' + detail + '。');
}
async function dvTemp(callback) {
  const dir = dvFs.mkdtempSync(dvPath.join(dvOs.tmpdir(), 'vc-device-'));
  dvFs.chmodSync(dir, 0o700);
  try { return await callback(dir); }
  finally { dvFs.rmSync(dir, { recursive: true, force: true }); }
}
function dvTool(exe, args, cwd, env, operation, timeout = 30000) {
  return new Promise((resolve, reject) => {
    const child = dvSpawn(exe, args, { cwd, env, stdio: ['ignore', 'pipe', 'pipe'] });
    let stdout = '', stderr = '', stopped = false, finished = false;
    const timer = setTimeout(() => { stopped = true; child.kill('SIGTERM'); }, timeout);
    const force = setTimeout(() => { if (!finished) child.kill('SIGKILL'); }, timeout + 2000);
    const receive = (key, data) => {
      if (stdout.length + stderr.length + data.length > 8 * 1024 * 1024) { stopped = true; child.kill('SIGTERM'); return; }
      if (key === 'out') stdout += data; else stderr += data;
    };
    child.stdout.setEncoding('utf8'); child.stderr.setEncoding('utf8');
    child.stdout.on('data', s => receive('out', s)); child.stderr.on('data', s => receive('err', s));
    child.on('error', () => { finished = true; clearTimeout(timer); clearTimeout(force); reject(dvFailure('tool unavailable', operation)); });
    child.on('close', code => {
      finished = true; clearTimeout(timer); clearTimeout(force);
      if (stopped || code !== 0) reject(dvFailure(stopped ? 'timeout' : stdout + '\n' + stderr, operation));
      else resolve({ stdout, stderr });
    });
  });
}
async function dvCommand(args, env, operation, timeout = 30000) {
  return dvTemp(async dir => {
    const output = dvPath.join(dir, 'result.json');
    await dvTool('/usr/bin/xcrun', ['devicectl', ...args, '--quiet', '--timeout', String(Math.floor(timeout / 1000)), '--json-output', output], dir, env, operation, timeout + 2000);
    let document;
    try {
      const s = dvFs.lstatSync(output);
      if (!s.isFile() || s.size > 8 * 1024 * 1024) throw Error('bad output');
      document = JSON.parse(dvFs.readFileSync(output, 'utf8'));
    } catch { throw Error(operation + '未返回有效结果文件。'); }
    if (!document.info || document.info.outcome !== 'success' || document.error) throw dvFailure(JSON.stringify(document), operation);
    return document;
  });
}
async function dvList(env = dvEnvironment()) {
  if (process.platform !== 'darwin') throw Error('真机列表只能从运行完整 Xcode 的 Mac 获取。');
  return dvNormalizeDevices(await dvCommand(['list', 'devices'], env, '读取设备列表'));
}
async function vcDevices() {
  return (await dvList()).map(d => d.public);
}
async function dvSelected(id, env = dvEnvironment()) {
  if (typeof id !== 'string' || !/^ios-[a-f0-9]{24}$/.test(id)) throw Error('请从设备列表明确选择一台 iPhone 或 iPad，不接受原始 UDID。');
  const device = (await dvList(env)).find(d => d.id === id);
  if (!device) throw Error('所选设备已不在列表中，请刷新并重新选择；不会自动改用其他设备。');
  if (!device.public.available) throw Error('所选设备不可用：' + device.public.detail + '。');
  return device;
}
function dvRequest(device) {
  if (!device || typeof device !== 'object' || Array.isArray(device)) throw Error('缺少真机部署选项。');
  if (Object.keys(device).some(k => !['id', 'team', 'bundle', 'launch', 'provision'].includes(k))) throw Error('真机部署选项含不支持的字段。');
  const value = { id: device.id, team: device.team === undefined ? '' : device.team, bundle: device.bundle === undefined ? '' : device.bundle, launch: device.launch, provision: device.provision };
  if (typeof value.id !== 'string' || !/^ios-[a-f0-9]{24}$/.test(value.id) || typeof value.launch !== 'boolean' || typeof value.provision !== 'boolean') throw Error('请明确选择真机以及安装后启动、自动配置签名选项。');
  if (typeof value.team !== 'string' || (value.team && !/^[A-Z0-9]{10}$/.test(value.team))) throw Error('Team ID 应为 10 位大写字母或数字，或留空沿用项目。');
  if (typeof value.bundle !== 'string' || (value.bundle && !/^[A-Za-z0-9-]+(?:\.[A-Za-z0-9-]+)+$/.test(value.bundle))) throw Error('Bundle ID 格式无效，或留空沿用项目。');
  return value;
}
function dvEvaluateSigning(facts, request, selected, now = Date.now()) {
  const fail = s => { throw Error('真机开发签名校验失败：' + s + '。'); };
  const bundle = facts.bundle, team = facts.signatureTeam;
  if (typeof bundle !== 'string' || !/^[A-Za-z0-9-]+(?:\.[A-Za-z0-9-]+)+$/.test(bundle)) fail('应用 Bundle ID 无效');
  if (!/^[A-Z0-9]{10}$/.test(team || '') || (request.team && request.team !== team)) fail('签名团队与请求不符');
  if (request.bundle && request.bundle !== bundle) fail('应用 Bundle ID 与请求不符');
  const version = s => typeof s === 'string' && /^\d+(?:\.\d+){1,2}$/.test(s) ? s.split('.').map(Number) : null;
  const minimum = version(facts.minimumOS), deviceOS = version(selected.public.os);
  if (!minimum || !deviceOS) fail('无法核对设备与应用的最低系统版本');
  for (let i = 0; i < 3; ++i) {
    if ((minimum[i] || 0) > (deviceOS[i] || 0)) fail('应用要求更高版本的 iOS');
    if ((minimum[i] || 0) < (deviceOS[i] || 0)) break;
  }
  if (!Array.isArray(facts.families) || (selected.family === 'iphone' ? !facts.families.includes(1) : !facts.families.some(f => f === 1 || f === 2))) fail('应用不支持所选设备类型');
  if (!Array.isArray(facts.profileTeams) || !facts.profileTeams.includes(team)) fail('描述文件不属于签名团队');
  if (facts.entitlements['com.apple.developer.team-identifier'] !== team) fail('签名权限中的团队不一致');
  if (facts.entitlements['get-task-allow'] !== true || facts.profileEntitlements['get-task-allow'] !== true) fail('需要启用 get-task-allow 的开发描述文件，不能使用分发签名');
  if (facts.profileAllDevices === true || !Array.isArray(facts.profileDevices) || !facts.profileDevices.some(d => typeof d === 'string' && d.toLowerCase() === selected.udid.toLowerCase())) fail('所选设备未包含在开发描述文件中');
  const expiry = Date.parse(facts.profileExpiry);
  if (!Number.isFinite(expiry) || expiry <= now) fail('描述文件已过期或有效期无法验证');
  const appID = facts.entitlements['application-identifier'], allowed = facts.profileEntitlements['application-identifier'];
  if (typeof appID !== 'string' || !Array.isArray(facts.profilePrefixes) || !facts.profilePrefixes.some(p => appID === p + '.' + bundle)) fail('签名 App ID 与应用标识不符');
  if (typeof allowed !== 'string' || !(allowed === appID || (allowed.endsWith('.*') && appID.startsWith(allowed.slice(0, -1))))) fail('描述文件未授权该应用标识');
  if (facts.certificateMatched !== true) fail('实际签名证书不在描述文件的证书列表中');
  return { bundle, team };
}
async function dvValidateApp({ app, info, request, selected, env }) {
  return dvTemp(async dir => {
    const run = (exe, args, operation = '验证开发签名') => dvTool(exe, args, dir, env, operation);
    const profile = dvPath.join(app, 'embedded.mobileprovision');
    if (!dvFs.existsSync(profile) || !dvFs.lstatSync(profile).isFile()) throw Error('应用缺少普通文件形式的 embedded.mobileprovision；需要真机开发签名。');
    await run('/usr/bin/codesign', ['--verify', '--deep', '--strict', '--verbose=2', app]);
    const display = await run('/usr/bin/codesign', ['-d', '--verbose=4', app]);
    const signature = display.stdout + '\n' + display.stderr;
    if (/Signature=adhoc/.test(signature) || !/^Authority=.+/m.test(signature)) throw Error('真机部署不接受临时签名或未签名应用。');
    const team = (signature.match(/^TeamIdentifier=([A-Z0-9]{10})$/m) || [])[1];
    const decoded = dvPath.join(dir, 'profile.plist');
    await run('/usr/bin/security', ['cms', '-D', '-i', profile, '-o', decoded]);
    const entitlements = await run('/usr/bin/codesign', ['-d', '--entitlements', ':-', app]);
    const signed = dvPath.join(dir, 'signed-entitlements.plist');
    dvFs.writeFileSync(signed, entitlements.stdout, { mode: 0o600, flag: 'wx' });
    const extract = async (file, key, type = 'json') => (await run('/usr/bin/plutil', ['-extract', key, type, '-o', '-', file])).stdout.trim();
    const parse = async (file, key) => { try { return JSON.parse(await extract(file, key)); } catch { throw Error('开发签名包含无法验证的必要字段：' + key + '。'); } };
    const readEntitlements = async file => {
      const result = await run('/usr/bin/plutil', ['-convert', 'json', '-o', '-', file]);
      try { return JSON.parse(result.stdout); } catch { throw Error('签名权限文件无效。'); }
    };
    const certPrefix = dvPath.join(dir, 'signer');
    await run('/usr/bin/codesign', ['-d', '--extract-certificates', certPrefix, app]);
    const leaf = dvFs.readFileSync(certPrefix + '0');
    const certXML = await extract(decoded, 'DeveloperCertificates', 'xml1');
    const certificateMatched = [...certXML.matchAll(/<data>\s*([A-Za-z0-9+/=\s]+)<\/data>/g)].some(m => Buffer.from(m[1].replace(/\s/g, ''), 'base64').equals(leaf));
    const facts = { bundle: info.CFBundleIdentifier, minimumOS: info.MinimumOSVersion, families: info.UIDeviceFamily, signatureTeam: team, entitlements: await readEntitlements(signed),
      profileEntitlements: await parse(decoded, 'Entitlements'), profileTeams: await parse(decoded, 'TeamIdentifier'),
      profilePrefixes: await parse(decoded, 'ApplicationIdentifierPrefix'), profileDevices: await parse(decoded, 'ProvisionedDevices'),
      profileExpiry: await extract(decoded, 'ExpirationDate', 'raw'), profileAllDevices: /<key>ProvisionsAllDevices<\/key>\s*<true\s*\/>/.test(dvFs.readFileSync(decoded, 'utf8')), certificateMatched };
    return dvEvaluateSigning(facts, request, selected);
  });
}
async function dvInstallApp({ request, selected, app, signing, env }) {
  const current = await dvSelected(request.id, env);
  if (current.core !== selected.core || current.udid !== selected.udid) throw Error('所选设备身份已变化，请重新选择。');
  const installed = await dvCommand(['device', 'install', 'app', '--device', current.core, app], env, '安装应用', 120000);
  const reported = installed.result && installed.result.installedApplications;
  if (Array.isArray(reported) && reported.length && !reported.some(a => (a.bundleID || a.bundleIdentifier) === signing.bundle)) throw Error('设备返回的安装标识与请求不符，请在设备上核对安装结果；不会自动重试。');
  const data = { event: 'installed', name: current.public.name, bundle: signing.bundle, launched: false };
  if (request.launch) {
    try {
      await dvCommand(['device', 'process', 'launch', '--device', current.core, signing.bundle], env, '启动已安装应用', 30000);
      data.launched = true;
    } catch (error) { data.launchError = error.message; }
  }
  return data;
}
