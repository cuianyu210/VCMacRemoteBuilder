// Optional Apple Debug sessions. Input is a narrow JSON protocol, never an LLDB command string.
const vcFs = require('node:fs');
const vcPath = require('node:path');
const vcSpawn = require('node:child_process').spawn;
const vcSpawnSync = require('node:child_process').spawnSync;
const vcUuid = require('node:crypto').randomUUID;
const vcDelay = ms => new Promise(resolve => setTimeout(resolve, ms));
const vcEvent = (log, event) => {
  const type = event.type || event.event;
  const data = { ...event, type, event: type };
  if (!data.message && typeof data.text === 'string') data.message = data.text;
  msg({ type: 'debug', data });
  if ((type === 'error' || type === 'status') && data.message) log('[' + (type === 'error' ? '调试错误' : '调试') + '] ' + data.message + '\n');
};
const vcUuidPattern = /^[A-Fa-f0-9]{8}-[A-Fa-f0-9]{4}-[A-Fa-f0-9]{4}-[A-Fa-f0-9]{4}-[A-Fa-f0-9]{12}$/;
function vcRecoverableDebuggerError(event) {
  return event.recoverable === true && ['break', 'pause', 'continue', 'next', 'step', 'out'].includes(event.command)
    && ['stopped', 'running'].includes(event.state);
}

function vcDesktop() {
  if (process.platform !== 'darwin' || typeof process.getuid !== 'function' || vcFs.statSync('/dev/console').uid !== process.getuid())
    throw Error('请先在 Mac 图形桌面登录与 SSH 相同的用户，再运行预览或调试。');
}

function vcJson(output, label) {
  try { return JSON.parse(output.stdout); } catch { throw Error(label + '未返回有效 JSON。'); }
}

async function vcPrepareSimulator({ build, env, log, run, iosMin }) {
  vcDesktop();
  const listing = vcJson(await run('/usr/bin/xcrun', ['simctl', 'list', '--json'], true), 'simctl');
  const devices = Object.entries(listing.devices || {}).flatMap(([runtime, rows]) => rows.map(d => ({ ...d, runtime })));
  const version = value => String(value || '').split('.').map(Number);
  const rank = parts => (parts[0] || 0) * 1e6 + (parts[1] || 0) * 1e3 + (parts[2] || 0);
  const encoded = parts => (parts[0] || 0) * 65536 + (parts[1] || 0) * 256 + (parts[2] || 0);
  const minimum = iosMin ? version(iosMin) : [0];
  const typesFor = runtime => {
    const declared = runtime.supportedDeviceTypes;
    const supported = Array.isArray(declared) ? declared.map(d => typeof d === 'string' ? (listing.devicetypes || []).find(t => t.identifier === d) : d).filter(Boolean) : listing.devicetypes || [];
    const runtimeVersion = encoded(version(runtime.version));
    const score = device => {
      const name = String(device.name || '');
      const generation = Number((name.match(/iPhone\s+(\d+)/) || [])[1] || 0);
      // Prefer the regular current iPhone, then the matching Pro variants.
      const current = /^iPhone 17$/.test(name) ? 4e6 : /^iPhone 17 Pro$/.test(name) ? 3e6 : /^iPhone 17 Pro Max$/.test(name) ? 2e6 : 0;
      return current + generation * 1000 + (/Pro Max/.test(name) ? 3 : /Pro/.test(name) ? 2 : 1);
    };
    return supported.filter(d => (d.productFamily === 'iPhone' || /iPhone/.test(d.name || '')) && typeof d.identifier === 'string')
      .filter(d => (typeof d.minRuntimeVersion !== 'number' || d.minRuntimeVersion <= runtimeVersion) && (typeof d.maxRuntimeVersion !== 'number' || d.maxRuntimeVersion >= runtimeVersion))
      .sort((a, b) => score(b) - score(a) || String(a.name).localeCompare(String(b.name), 'en', { numeric: true }));
  };
  const marker = vcPath.join(build, '.vc-owned-simulator.json');
  let device;
  if (vcFs.existsSync(marker)) {
    if (!vcFs.lstatSync(marker).isFile() || vcFs.statSync(marker).size > 8192) throw Error('模拟器所有权标记无效。');
    const saved = JSON.parse(vcFs.readFileSync(marker, 'utf8'));
    if (saved.schema !== 1 || !vcUuidPattern.test(saved.udid || '') || !/^VCMacRemoteBuilder-[A-Fa-f0-9-]+$/.test(saved.name || ''))
      throw Error('模拟器所有权标记格式无效。');
    device = devices.find(d => d.udid === saved.udid && d.name === saved.name && d.runtime === saved.runtime && d.isAvailable !== false);
    if (!device) throw Error('本项目专用模拟器已不可用；请在 Xcode 中恢复相应 runtime，或备份并移走 ' + marker + ' 后重试。');
    const runtime = (listing.runtimes || []).find(r => r.identifier === device.runtime && r.isAvailable !== false && /\.iOS-/.test(r.identifier || ''));
    if (!runtime || rank(version(runtime.version)) < rank(minimum)) throw Error('已有专用模拟器的 iOS runtime 不满足所选最低版本；没有删除、重置或替换此模拟器。');
  } else {
    const runtimes = (listing.runtimes || []).filter(r => r.isAvailable !== false && /\.iOS-/.test(r.identifier || '') && rank(version(r.version)) >= rank(minimum));
    runtimes.sort((a, b) => rank(version(b.version)) - rank(version(a.version)));
    const runtime = runtimes.find(r => typesFor(r).length > 0);
    if (!runtime) throw Error('没有可用的 iOS Simulator runtime；请在 Xcode Settings → Components 安装兼容版本。不会改用真机。');
    const type = typesFor(runtime)[0];
    if (!type) throw Error('未找到可用于 iOS Simulator 的 iPhone 设备类型。');
    const name = 'VCMacRemoteBuilder-' + vcUuid();
    const id = (await run('/usr/bin/xcrun', ['simctl', 'create', name, type.identifier, runtime.identifier], true)).stdout.trim();
    if (!vcUuidPattern.test(id)) throw Error('simctl create 未返回有效设备 UUID。');
    const saved = { schema: 1, udid: id, name, runtime: runtime.identifier, deviceTypeIdentifier: type.identifier };
    vcFs.writeFileSync(marker, JSON.stringify(saved) + '\n', { flag: 'wx', mode: 0o600 });
    device = { ...saved, state: 'Shutdown' };
    log('[模拟器] 已创建本项目专用 iPhone，不安装到已有个人模拟器或真机。\n');
  }
  if (device.state !== 'Booted') await run('/usr/bin/xcrun', ['simctl', 'boot', device.udid]);
  await run('/usr/bin/xcrun', ['simctl', 'bootstatus', device.udid, '-b']);
  const developer = env.DEVELOPER_DIR || (await run('/usr/bin/xcode-select', ['-p'], true)).stdout.trim();
  const simulatorApp = vcPath.join(developer, 'Applications', 'Simulator.app');
  if (!vcFs.existsSync(simulatorApp)) throw Error('找不到当前 Xcode 的 Simulator.app。');
  await run('/usr/bin/open', ['-a', simulatorApp, '--args', '-CurrentDeviceUDID', device.udid]);
  log('[模拟器] ' + device.name + ' · ' + device.udid + '\n');
  return { udid: device.udid, name: device.name, runtime: device.runtime, owned: true, arch: process.arch === 'arm64' ? 'arm64' : 'x86_64' };
}

// Install only into the dedicated CoreSimulator device created by this project.
// A failed optional launch does not undo or misreport a confirmed installation.
async function vcInstallSimulator({ app, info, sim, env, log, run, device = {} }) {
  vcDesktop();
  if (!sim || sim.owned !== true || !vcUuidPattern.test(sim.udid || '') || !/^VCMacRemoteBuilder-[A-Fa-f0-9-]+$/.test(sim.name || ''))
    throw Error('安装目标必须是本项目创建的专用 iOS Simulator。');
  if (!device || typeof device !== 'object' || (device.launch !== undefined && typeof device.launch !== 'boolean')) throw Error('模拟器安装选项无效。');
  const bundle = info && info.CFBundleIdentifier;
  const executable = info && info.CFBundleExecutable;
  if (typeof bundle !== 'string' || !/^[A-Za-z0-9][A-Za-z0-9.-]{0,254}$/.test(bundle) || typeof executable !== 'string' || !executable || /[\\/\x00-\x1f]/.test(executable) || executable === '.' || executable === '..')
    throw Error('模拟器应用缺少有效 Bundle Identifier 或可执行文件名称。');
  const input = vcFs.realpathSync(app);
  if (!input.endsWith('.app') || !vcFs.statSync(input).isDirectory() || info.CFBundlePackageType !== 'APPL' || !Array.isArray(info.CFBundleSupportedPlatforms) || !info.CFBundleSupportedPlatforms.includes('iPhoneSimulator'))
    throw Error('安装源必须是已经验证的 iPhoneSimulator .app，不能安装真机 IPA。');
  const containedExecutable = dir => {
    const value = vcFs.realpathSync(vcPath.join(dir, executable));
    const rel = vcPath.relative(dir, value);
    if (!rel || rel === '..' || rel.startsWith('..' + vcPath.sep) || vcPath.isAbsolute(rel) || !vcFs.statSync(value).isFile()) throw Error('应用可执行文件越出 .app 目录。');
    return value;
  };
  const original = containedExecutable(input);
  const listing = vcJson(await run('/usr/bin/xcrun', ['simctl', 'list', 'devices', '--json'], true), 'simctl devices');
  const selected = Object.entries(listing.devices || {}).flatMap(([runtime, rows]) => rows.map(d => ({ ...d, runtime })))
    .find(d => d.udid === sim.udid && d.name === sim.name && d.isAvailable !== false && d.state === 'Booted' && /\.iOS-/.test(d.runtime));
  if (!selected || (sim.runtime && selected.runtime !== sim.runtime)) throw Error('所选专用 iOS Simulator 不存在、未启动或 runtime 不匹配。');
  await run('/usr/bin/xcrun', ['simctl', 'install', sim.udid, input]);
  const installedRaw = (await run('/usr/bin/xcrun', ['simctl', 'get_app_container', sim.udid, bundle, 'app'], true)).stdout.trim();
  if (!vcPath.isAbsolute(installedRaw)) throw Error('simctl 未返回已安装应用的绝对路径。');
  const installed = vcFs.realpathSync(installedRaw);
  const components = installed.split(vcPath.sep);
  const devicesAt = components.findIndex((part, i) => part === 'CoreSimulator' && components[i + 1] === 'Devices');
  if (devicesAt < 0 || String(components[devicesAt + 2]).toLowerCase() !== sim.udid.toLowerCase() || !installed.endsWith('.app') || !vcFs.statSync(installed).isDirectory())
    throw Error('已安装应用路径不属于所选模拟器，拒绝继续启动。');
  const installedInfo = vcJson(await run('/usr/bin/plutil', ['-convert', 'json', '-o', '-', vcPath.join(installed, 'Info.plist')], true), '已安装 Info.plist');
  if (installedInfo.CFBundleIdentifier !== bundle || installedInfo.CFBundleExecutable !== executable || installedInfo.CFBundlePackageType !== 'APPL' || !Array.isArray(installedInfo.CFBundleSupportedPlatforms) || !installedInfo.CFBundleSupportedPlatforms.includes('iPhoneSimulator'))
    throw Error('安装后的应用标识或平台与构建产物不一致。');
  const digest = filename => {
    const fd = vcFs.openSync(filename, 'r');
    const hash = require('node:crypto').createHash('sha256'), data = Buffer.alloc(256 * 1024);
    try { for (;;) { const count = vcFs.readSync(fd, data, 0, data.length, null); if (!count) break; hash.update(data.subarray(0, count)); } }
    finally { vcFs.closeSync(fd); }
    return hash.digest('hex');
  };
  if (digest(original) !== digest(containedExecutable(installed))) throw Error('安装后的可执行文件与本次构建不一致；未确认安装成功。');
  log('[安装确认] 应用标识、模拟器归属和可执行文件 SHA-256 一致。\n');
  const result = { event: 'installed', name: sim.name, bundle, launched: false, simulator: true };
  if (device.launch === true) {
    try {
      const output = (await run('/usr/bin/xcrun', ['simctl', 'launch', '--terminate-running-process', sim.udid, bundle], true)).stdout.trim();
      const escaped = bundle.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
      const match = output.match(new RegExp('(?:^|\\n)' + escaped + ':\\s*(\\d+)\\s*$'));
      if (!match || Number(match[1]) < 2) throw Error('simctl 没有返回本次启动的有效 PID。');
      result.launched = true;
      log('[启动确认] 已启动本次安装的模拟器应用。\n');
    } catch (error) {
      result.launchError = error.message;
      log('[安装成功，启动失败] ' + error.message + '\n');
    }
  }
  msg({ type: 'device', data: result });
  return [];
}

function vcBreakpoint(source, file, line) {
  if (typeof file !== 'string' || !file || file.length > 4096 || /[\\\x00-\x1f]/.test(file) || vcPath.posix.isAbsolute(file) || file.split('/').some(p => !p || p === '.' || p === '..'))
    throw Error('断点文件必须是项目内的相对路径。');
  if (!Number.isInteger(line) || line < 1 || line > 1000000) throw Error('断点行号必须为 1–1000000 的整数。');
  const real = vcFs.realpathSync(vcPath.join(source, file));
  const rel = vcPath.relative(source, real);
  if (!rel || rel === '..' || rel.startsWith('..' + vcPath.sep) || vcPath.isAbsolute(rel) || !vcFs.statSync(real).isFile()) throw Error('断点文件不在源码目录内。');
  return { file: rel.split(vcPath.sep).join('/'), line };
}

function vcCommands(source, file, log, stopped, state) {
  let pending = '', bytes = 0;
  // Node's pipe stream uses libuv readiness polling and handles Unix EAGAIN.
  // The earlier synchronous source transfer is complete before this is opened.
  const input = process.stdin;
  input.setEncoding('utf8');
  const onData = part => {
    bytes += Buffer.byteLength(part);
    if (bytes > 4 * 1024 * 1024) { vcEvent(log, { type: 'error', message: '调试指令流超过限制。' }); stopped(); input.pause(); return; }
    pending += part;
    if (pending.length > 65536) { vcEvent(log, { type: 'error', message: '调试指令过长。' }); stopped(); input.pause(); return; }
    let n;
    while ((n = pending.indexOf('\n')) >= 0) {
      const text = pending.slice(0, n); pending = pending.slice(n + 1);
      if (!text.trim()) continue;
      let command;
      try {
        command = JSON.parse(text);
        if (!command || !['next', 'step', 'out', 'continue', 'stop', 'break', 'pause'].includes(command.op)) throw Error('未知调试操作。');
      } catch (e) { vcEvent(log, { type: 'error', message: '指令未执行：' + e.message }); continue; }
      let safe;
      try {
        safe = command.op === 'break' ? { op: 'break', ...vcBreakpoint(source, command.file, command.line) } : { op: command.op };
      } catch (e) {
        // This rejected edit never reaches LLDB, so the last real stop remains valid.
        vcEvent(log, { type: 'error', message: '指令未执行：' + e.message, recoverable: true, command: 'break', state: state() });
        continue;
      }
      try {
        vcFs.appendFileSync(file, JSON.stringify(safe) + '\n', { mode: 0o600 });
        if (['continue', 'next', 'step', 'out'].includes(safe.op)) state('running');
        if (safe.op === 'stop') stopped();
      } catch (e) { vcEvent(log, { type: 'error', message: '指令通道写入失败：' + e.message }); stopped(); }
    }
  };
  const onError = e => { vcEvent(log, { type: 'error', message: '指令通道关闭：' + e.message }); stopped(); };
  input.on('data', onData); input.on('error', onError); input.on('end', stopped); input.resume();
  return () => { input.pause(); input.off('data', onData); input.off('error', onError); input.off('end', stopped); if (typeof input.unref === 'function') input.unref(); };
}

function vcTail(file, sink) {
  let offset = 0, pending = '';
  const decoder = new (require('node:string_decoder').StringDecoder)('utf8');
  const poll = () => {
    const length = vcFs.statSync(file).size;
    if (length < offset) throw Error('会话日志被意外截断。');
    if (length === offset) return;
    const size = Math.min(64 * 1024, length - offset), bytes = Buffer.alloc(size);
    const fd = vcFs.openSync(file, 'r');
    let read;
    try { read = vcFs.readSync(fd, bytes, 0, size, offset); } finally { vcFs.closeSync(fd); }
    offset += read;
    pending += decoder.write(bytes.subarray(0, read));
    let n;
    while ((n = pending.indexOf('\n')) >= 0) { const line = pending.slice(0, n); pending = pending.slice(n + 1); sink(line); }
    if (pending.length > 65536) { sink(pending); pending = ''; }
  };
  poll.flush = () => { poll(); pending += decoder.end(); if (pending) { sink(pending); pending = ''; } };
  return poll;
}

async function vcRunSession({ app, exe, info, sim, staging, source, env, log, action, breakFile = '', breakLine = 0, run }) {
  vcDesktop();
  if (!['preview', 'debug', 'logs'].includes(action)) throw Error('未知调试会话。');
  const dir = vcFs.mkdtempSync(vcPath.join(staging, 'session-'));
  vcFs.chmodSync(dir, 0o700);
  const files = Object.fromEntries(['stdout', 'stderr', 'app', 'commands', 'events'].map(n => [n, vcPath.join(dir, n + '.log')]));
  for (const file of Object.values(files)) vcFs.writeFileSync(file, '', { flag: 'wx', mode: 0o600 });
  let initial = {};
  if (action === 'debug' && (breakFile || breakLine)) initial = vcBreakpoint(source, breakFile, breakLine);
  let stopped = false, launched = false, appPid = 0, lldbPid = 0, lldbExited = false, lldbCode;
  let ownMac, bundle = info.CFBundleIdentifier;
  let debuggerStarted = false;
  let debuggerState = 'running';
  let sawExit = false, sawStop = false, lastDebuggerError = '', cleanupUnconfirmed = false;
  if (sim && (typeof bundle !== 'string' || !/^[A-Za-z0-9][A-Za-z0-9.-]{0,254}$/.test(bundle))) throw Error('模拟器应用 Bundle Identifier 无效。');
  const stop = () => { stopped = true; };
  const disconnect = vcCommands(source, files.commands, log, stop, value => {
    if (value) debuggerState = value;
    return debuggerState;
  });
  const signal = () => {
    stopped = true;
    try { vcFs.appendFileSync(files.commands, '{"op":"stop"}\n'); } catch {}
    if (ownMac) try { ownMac.kill('SIGTERM'); } catch {}
    if (sim && launched) vcSpawnSync('/usr/bin/xcrun', ['simctl', 'terminate', sim.udid, bundle], { env, timeout: 4000, stdio: 'ignore' });
    if (lldbPid) try { process.kill(lldbPid, 'SIGTERM'); } catch {}
  };
  process.once('SIGTERM', signal); process.once('SIGINT', signal); process.once('SIGHUP', signal);
  const eventTail = vcTail(files.events, line => {
    if (!line.trim()) return;
    let event;
    try { event = JSON.parse(line); } catch { throw Error('LLDB 事件文件包含无效 JSON。'); }
    if (!event || typeof event !== 'object' || !['stop', 'log', 'error', 'exit', 'launched', 'status', 'breakpoint'].includes(event.type || event.event)) throw Error('LLDB 返回未知事件。');
    const type = event.type || event.event;
    if (type === 'stop') { sawStop = true; debuggerState = 'stopped'; }
    if (type === 'error') {
      event.recoverable = vcRecoverableDebuggerError(event);
      if (!event.recoverable) lastDebuggerError = event.message || event.text || 'LLDB 调试失败';
    }
    if (type === 'exit') { sawExit = true; cleanupUnconfirmed = /退出未确认|尚未确认/.test(event.message || event.text || ''); }
    if (Number.isInteger(event.pid) && event.pid > 1) { appPid = event.pid; launched = true; }
    vcEvent(log, event);
  });
  const outTail = vcTail(files.stdout, line => { if (action === 'debug') vcFs.appendFileSync(files.app, line + '\n'); else log('[App stdout] ' + line + '\n'); });
  const errTail = vcTail(files.stderr, line => { if (action === 'debug') vcFs.appendFileSync(files.app, line + '\n'); else log('[App stderr] ' + line + '\n'); });
  async function terminateSim() {
    if (sim && launched) {
      if (!(sawExit && !cleanupUnconfirmed && sawStop)) {
        try { await run('/usr/bin/xcrun', ['simctl', 'terminate', sim.udid, bundle]); }
        catch(e) { if(!/found nothing to terminate|No such process/i.test(e.message)) throw e; }
      }
      launched = false; appPid = 0;
    }
  }
  async function launch(wait) {
    if (sim) {
      await run('/usr/bin/xcrun', ['simctl', 'install', sim.udid, app]);
      const args = ['simctl', 'launch', '--terminate-running-process', '--stdout=' + files.stdout, '--stderr=' + files.stderr];
      if (wait) args.push('--wait-for-debugger');
      args.push(sim.udid, bundle);
      const text = (await run('/usr/bin/xcrun', args, true)).stdout.trim();
      const escaped = bundle.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
      const match = text.match(new RegExp('(?:^|\\n)' + escaped + ':\\s*(\\d+)\\s*$'));
      if (!match || Number(match[1]) < 2) throw Error('simctl launch 未返回本次应用的有效 PID；拒绝附加。');
      appPid = Number(match[1]); launched = true;
    } else {
      const out = vcFs.openSync(files.stdout, 'a'), err = vcFs.openSync(files.stderr, 'a');
      try {
        ownMac = vcSpawn(exe, [], { cwd: vcPath.dirname(app), env, detached: true, stdio: ['ignore', out, err] });
        await new Promise((resolve, reject) => { ownMac.once('spawn', resolve); ownMac.once('error', reject); });
        appPid = ownMac.pid; launched = true; ownMac.unref();
      } finally { vcFs.closeSync(out); vcFs.closeSync(err); }
    }
    vcEvent(log, { type: 'launched', pid: appPid, simulator: sim ? sim.udid : null, mode: wait ? 'debug' : action });
  }
  try {
    if (action === 'debug') {
      if (typeof vcPython !== 'string' || !vcPython) throw Error('缺少内嵌 LLDB 驱动。');
      const python = vcPath.join(dir, 'vcdebug.py');
      vcFs.writeFileSync(python, vcPython, { flag: 'wx', mode: 0o600 });
      const config = vcPath.join(dir, 'config.json');
      vcFs.writeFileSync(config, JSON.stringify(initial) + '\n', { flag: 'wx', mode: 0o600 });
      if (sim) await launch(true);
      const quote = s => '"' + s.replace(/\\/g, '\\\\').replace(/"/g, '\\"') + '"';
      const args = ['lldb', '--no-lldbinit', '--batch',
        '-o','settings set target.prefer-dynamic-value no-dynamic-values',
        '-o','settings set frame-format "VC-frame\\n"',
        '-o','settings set thread-format "VC-thread\\n"',
        '-o', 'command script import ' + quote(python), '-o', 'script vcdebug.run(lldb.debugger)'];
      const debugEnv = { ...env, VCB_EXE: exe, VCB_SOURCE: source, VCB_PID: sim ? String(appPid) : '', VCB_LOG: files.app, VCB_CONFIG: config, VCB_COMMANDS: files.commands, VCB_EVENTS: files.events };
      const child = vcSpawn('/usr/bin/xcrun', args, { cwd: source, env: debugEnv, stdio: ['ignore', 'pipe', 'pipe'] });
      await new Promise((resolve, reject) => { child.once('spawn', resolve); child.once('error', reject); });
      debuggerStarted = true; lldbPid = child.pid;
      child.stdout.setEncoding('utf8'); child.stderr.setEncoding('utf8');
      child.stdout.on('data', s => log('[LLDB] ' + s)); child.stderr.on('data', s => log('[LLDB] ' + s));
      child.on('close', code => { lldbExited = true; lldbCode = code; });
      vcEvent(log, { type: 'status', message: 'LLDB 会话已启动；等待 main 或初始断点。单步命令只作用于本次进程。' });
      const end = Date.now() + 5 * 60 * 1000;
      while (!lldbExited && !stopped && Date.now() < end) { outTail(); errTail(); eventTail(); await vcDelay(120); }
      if (!lldbExited) {
        vcFs.appendFileSync(files.commands, '{"op":"stop"}\n');
        for (let i = 0; i < 67 && !lldbExited; ++i) { outTail(); errTail(); eventTail(); await vcDelay(120); }
        if (!lldbExited) { child.kill('SIGTERM'); await vcDelay(400); }
        if (!lldbExited) child.kill('SIGKILL');
      }
      outTail.flush(); errTail.flush(); eventTail.flush();
      if (sim) await terminateSim();
      if (!sawExit || cleanupUnconfirmed) throw Error('LLDB 已结束，但应用退出未确认；请在 Mac/模拟器检查并关闭本次预览。');
      if (!sawStop && lastDebuggerError && !stopped) throw Error(lastDebuggerError);
      if (lldbExited && lldbCode !== 0) throw Error('LLDB 未正常退出（' + (lldbCode ?? '收到信号') + '）；请检查会话日志。');
      vcEvent(log, { type: 'status', message: stopped ? '调试会话已停止。' : '调试会话已结束。' });
    } else {
      await launch(false);
      const duration = action === 'logs' ? 60000 : 12000;
      log('[预览] 已启动本次应用；' + (action === 'logs' ? '最多观察 60 秒日志。' : '观察前 12 秒启动日志。') + '\n');
      const end = Date.now() + duration;
      while (!stopped && Date.now() < end) { outTail(); errTail(); await vcDelay(200); }
      outTail.flush(); errTail.flush();
      if (stopped) { if (ownMac) ownMac.kill('SIGTERM'); await terminateSim(); }
      vcEvent(log, { type: 'status', message: stopped ? '已停止本次启动的应用。' : '日志观察结束，应用保留在 Mac / 模拟器中。' });
    }
  } catch (error) {
    outTail(); errTail();
    vcEvent(log, { type: 'error', message: error.message });
    if (sim && launched) { try { await terminateSim(); } catch (e) { log('[清理] ' + e.message + '\n'); } }
    if (!debuggerStarted && !launched && action === 'debug' && !stopped) {
      log('[调试回退] LLDB 未启动目标；请改用“预览 / 日志”，原错误已记录。\n');
    }
    throw error;
  } finally {
    disconnect();
    process.removeListener('SIGTERM', signal); process.removeListener('SIGINT', signal); process.removeListener('SIGHUP', signal);
    log('[会话日志] ' + dir + '\n');
  }
  return [];
}
