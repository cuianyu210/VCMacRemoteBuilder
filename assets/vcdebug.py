"""Owned-workbench LLDB session. Import with LLDB, then vcdebug.run(lldb.debugger).

Control is JSONL only. No LLDB command strings, expressions, object descriptions,
custom variable summaries, shell commands, or arbitrary PID selection are exposed.
"""
import codecs
import ctypes
import json
import os
from pathlib import Path, PurePosixPath
import stat
import struct
import time

import lldb


def _private_file(name, create=False):
    raw = os.environ.get(name, "")
    if not raw or not os.path.isabs(raw):
        raise ValueError(name + " 必须是私有会话内的绝对文件路径。")
    path = Path(raw)
    parent = path.parent.stat()
    if parent.st_uid != os.getuid() or parent.st_mode & 0o077:
        raise ValueError(name + " 的父目录必须由当前用户所有且权限为 0700。")
    if create and not path.exists():
        fd = os.open(str(path), os.O_WRONLY | os.O_CREAT | os.O_EXCL | getattr(os, "O_NOFOLLOW", 0), 0o600)
        os.close(fd)
    info = path.lstat()
    if not stat.S_ISREG(info.st_mode) or info.st_uid != os.getuid() or info.st_mode & 0o077 or info.st_nlink != 1:
        raise ValueError(name + " 必须是当前用户的普通私有文件，不能是链接。")
    return path


def _inside(root, item):
    try:
        item.relative_to(root)
        return item != root
    except ValueError:
        return False


def _mach_uuids(path):
    """Compare actual executable UUIDs before attaching to the one supplied PID."""
    uuids = set()
    with open(path, "rb") as f:
        size = os.fstat(f.fileno()).st_size

        def read(offset, count):
            if offset < 0 or count < 0 or offset + count > size:
                raise ValueError("Mach-O 文件范围无效。")
            f.seek(offset)
            data = f.read(count)
            if len(data) != count:
                raise ValueError("Mach-O 文件被截断。")
            return data

        def image(offset, length):
            magic = read(offset, 4)
            formats = {b"\xcf\xfa\xed\xfe": ("<", 32), b"\xfe\xed\xfa\xcf": (">", 32),
                       b"\xce\xfa\xed\xfe": ("<", 28), b"\xfe\xed\xfa\xce": (">", 28)}
            if magic not in formats:
                raise ValueError("调试目标不是 Mach-O 可执行文件。")
            endian, header_size = formats[magic]
            fields = struct.unpack(endian + "7I", read(offset, 28))
            if fields[3] != 2 or fields[4] > 4096 or fields[5] > 16 * 1024 * 1024 or header_size + fields[5] > length:
                raise ValueError("调试目标不是有效的 MH_EXECUTE 文件。")
            position, end = offset + header_size, offset + header_size + fields[5]
            for _ in range(fields[4]):
                command, command_size = struct.unpack(endian + "II", read(position, 8))
                if command_size < 8 or position + command_size > end:
                    raise ValueError("Mach-O load command 无效。")
                if command == 0x1B and command_size >= 24:
                    uuids.add(read(position + 8, 16).hex())
                position += command_size

        magic = read(0, 4)
        fats = {b"\xca\xfe\xba\xbe": (">", False), b"\xbe\xba\xfe\xca": ("<", False),
                b"\xca\xfe\xba\xbf": (">", True), b"\xbf\xba\xfe\xca": ("<", True)}
        if magic in fats:
            endian, wide = fats[magic]
            count = struct.unpack(endian + "I", read(4, 4))[0]
            if not 1 <= count <= 32:
                raise ValueError("Mach-O 架构数量无效。")
            width = 32 if wide else 20
            for i in range(count):
                data = read(8 + i * width, width)
                offset, length = struct.unpack_from(endian + ("QQ" if wide else "II"), data, 8)
                image(offset, length)
        else:
            image(0, size)
    if not uuids:
        raise ValueError("目标缺少 Mach-O UUID，不能核对调试进程身份。")
    return uuids


def _pid_executable(pid):
    library = ctypes.CDLL("/usr/lib/libproc.dylib", use_errno=True)
    function = library.proc_pidpath
    function.argtypes = [ctypes.c_int, ctypes.c_void_p, ctypes.c_uint32]
    function.restype = ctypes.c_int
    buffer = ctypes.create_string_buffer(4096)
    if function(pid, buffer, len(buffer)) <= 0:
        raise ValueError("无法核对工作台启动的模拟器进程；PID 可能已退出。")
    return Path(os.fsdecode(buffer.value)).resolve(strict=True)


def _file_spec(spec):
    name = spec.GetFilename() or ""
    return os.path.join(spec.GetDirectory() or "", name) if name else ""


def _frame_location(frame, root):
    entry = frame.GetLineEntry()
    if not entry.IsValid():
        return "", 0, None
    raw = _file_spec(entry.GetFileSpec())
    line = int(entry.GetLine())
    resolved = Path(raw).resolve() if raw else None
    if resolved and _inside(root, resolved):
        return resolved.relative_to(root).as_posix(), line, resolved
    return raw, line, None


def _source_excerpt(path, line):
    if path is None or line < 1 or not path.is_file() or path.stat().st_size > 2 * 1024 * 1024:
        return "", 0
    start, end = max(1, line - 10), line + 14
    lines = []
    with path.open("r", encoding="utf-8", errors="replace") as source:
        for number, text in enumerate(source, 1):
            if number > end:
                break
            if number >= start:
                lines.append(text.rstrip("\r\n")[:4096])
    return "\n".join(lines), start


def _raw_value(value):
    raw = value.GetNonSyntheticValue()
    raw.SetPreferDynamicValue(lldb.eNoDynamicValues)
    raw.SetPreferSyntheticValue(False)
    text = raw.GetValue()
    if text is not None:
        return text[:1024]
    error = raw.GetError()
    if error.Fail():
        return "<" + (error.GetCString() or "不可用")[:256] + ">"
    pieces = []
    for index in range(min(raw.GetNumChildren(), 8)):
        child = raw.GetChildAtIndex(index).GetNonSyntheticValue()
        child.SetPreferDynamicValue(lldb.eNoDynamicValues)
        child.SetPreferSyntheticValue(False)
        pieces.append((child.GetName() or str(index)) + "=" + (child.GetValue() or "{…}")[:256])
    return "{" + ", ".join(pieces) + (", …" if raw.GetNumChildren() > 8 else "") + "}"


def _kill_owned(process, pid, listener=None):
    if not process.IsValid() or int(process.GetProcessID()) != pid:
        raise RuntimeError("不会终止身份不符的进程。")
    terminal = (lldb.eStateExited, lldb.eStateDetached, lldb.eStateUnloaded, lldb.eStateInvalid)
    if process.GetState() in terminal:
        return
    error = process.Kill()
    if error.Fail():
        raise RuntimeError("终止调试进程失败：" + (error.GetCString() or "未知错误"))
    deadline = time.monotonic() + 5
    while process.GetState() not in terminal and time.monotonic() < deadline:
        if listener is not None:
            event = lldb.SBEvent()
            while listener.GetNextEvent(event):
                event = lldb.SBEvent()
        time.sleep(0.05)
    if process.GetState() not in terminal:
        raise RuntimeError("终止请求已发送，但尚未确认进程退出。")


def run(debugger):
    """Run one private workbench session using the caller's SBDebugger."""
    process = target = None
    owned_pid = None
    listener = None
    event_fd = command_file = log_file = None
    original_async = debugger.GetAsync()
    emit = None
    finished = False
    try:
        events_path = _private_file("VCB_EVENTS", True)
        event_fd = os.open(str(events_path), os.O_WRONLY | os.O_APPEND | getattr(os, "O_NOFOLLOW", 0))

        def emit(event, **fields):
            record = {"event": event, **fields, "pid": owned_pid or 0}
            data = (json.dumps(record, ensure_ascii=False) + "\n").encode("utf-8")
            while data:
                count = os.write(event_fd, data)
                if count <= 0:
                    raise OSError("事件文件写入中断。")
                data = data[count:]

        commands_path = _private_file("VCB_COMMANDS")
        config_path = _private_file("VCB_CONFIG")
        log_path = _private_file("VCB_LOG", True)
        # A Stop may arrive while Xcode is still launching. This file is inside
        # a private, freshly generated session directory owned by the worker.
        if commands_path.stat().st_size > 65536:
            raise ValueError("启动时调试命令过多。")
        if config_path.stat().st_size > 65536:
            raise ValueError("初始调试配置过大。")
        config = json.loads(config_path.read_text(encoding="utf-8"))
        if not isinstance(config, dict) or set(config) - {"file", "line"}:
            raise ValueError("初始配置只接受 file 和 line。")
        raw_exe, raw_root = os.environ.get("VCB_EXE", ""), os.environ.get("VCB_SOURCE", "")
        if not os.path.isabs(raw_exe) or not os.path.isabs(raw_root):
            raise ValueError("VCB_EXE 和 VCB_SOURCE 必须是绝对路径。")
        executable, root = Path(raw_exe).resolve(strict=True), Path(raw_root).resolve(strict=True)
        if not executable.is_file() or executable.stat().st_uid != os.getuid() or not root.is_dir() or not any(p.suffix == ".app" for p in executable.parents):
            raise ValueError("只允许工作台构建的 .app 可执行文件。")
        expected_uuids = _mach_uuids(executable)
        raw_pid = os.environ.get("VCB_PID", "")
        attach_pid = None
        if raw_pid:
            if not raw_pid.isdecimal() or not 1 < int(raw_pid) <= 2147483647:
                raise ValueError("VCB_PID 必须来自本次 simctl launch，不能由界面任意指定。")
            attach_pid = int(raw_pid)
            actual = _pid_executable(attach_pid)
            if "CoreSimulator" not in actual.parts or "Devices" not in actual.parts or actual.stat().st_uid != os.getuid() or actual.name != executable.name or not any(p.suffix == ".app" for p in actual.parents) or not expected_uuids.intersection(_mach_uuids(actual)):
                raise ValueError("模拟器 PID 的程序与本次构建 UUID 不符，拒绝附加。")
        command_file = commands_path.open("rb", buffering=0)
        command_identity = (os.fstat(command_file.fileno()).st_dev, os.fstat(command_file.fileno()).st_ino)
        log_file = log_path.open("rb", buffering=0)
        decoder = codecs.getincrementaldecoder("utf-8")("replace")
        listener = lldb.SBListener("VCB-private-session")
        debugger.SetAsync(True)
        target = debugger.CreateTarget(str(executable))
        if not target.IsValid():
            raise RuntimeError("LLDB 无法创建本次构建的调试目标。")
        debugger.SetSelectedTarget(target)
        main_breakpoint = target.BreakpointCreateByName("main", executable.name)
        if not main_breakpoint.IsValid() or main_breakpoint.GetNumLocations() == 0:
            raise RuntimeError("未找到 main 符号；请使用保留调试符号的 Debug 构建。")
        main_breakpoint.SetOneShot(True)

        def breakpoint(spec):
            file, line = spec.get("file"), spec.get("line")
            if not isinstance(file, str) or not file or "\\" in file or any(ord(c) < 32 for c in file):
                raise ValueError("断点文件必须是源码根目录内的相对路径。")
            relative = PurePosixPath(file)
            if relative.is_absolute() or any(p in (".", "..") for p in file.split("/")) or "" in file.split("/"):
                raise ValueError("断点路径不能越出源码根目录。")
            location = (root / file).resolve(strict=True)
            if not _inside(root, location) or not location.is_file() or type(line) is not int or not 1 <= line <= 10000000:
                raise ValueError("断点文件或行号无效。")
            bp = target.BreakpointCreateByLocation(str(location), line)
            if not bp.IsValid():
                raise RuntimeError("LLDB 无法创建断点。")
            emit("log", text="断点 #{}：{}:{}，{} 个已解析位置{}。\n".format(bp.GetID(), file, line, bp.GetNumLocations(), "（等待模块加载）" if not bp.GetNumLocations() else ""))
            return bp

        if config:
            breakpoint(config)
        error = lldb.SBError()
        if attach_pid is not None:
            process = target.AttachToProcessWithID(listener, attach_pid, error)
            if error.Fail() or not process.IsValid():
                raise RuntimeError("附加模拟器进程失败：" + (error.GetCString() or "未知错误"))
            actual = _pid_executable(attach_pid)
            if process.GetProcessID() != attach_pid or not expected_uuids.intersection(_mach_uuids(actual)):
                process.Detach()
                process = None
                raise RuntimeError("附加后进程身份发生变化，已立即分离。")
            owned_pid = attach_pid
        else:
            launch = lldb.SBLaunchInfo([])
            launch.SetListener(listener)
            launch.SetWorkingDirectory(str(root))
            flags = launch.GetLaunchFlags() | lldb.eLaunchFlagDebug | lldb.eLaunchFlagStopAtEntry
            flags &= ~(lldb.eLaunchFlagLaunchInShell | lldb.eLaunchFlagDisableASLR)
            launch.SetLaunchFlags(flags)
            if not launch.AddOpenFileAction(0, "/dev/null", True, False) or not launch.AddOpenFileAction(1, str(log_path), False, True) or not launch.AddDuplicateFileAction(1, 2):
                raise RuntimeError("无法设置应用的标准输出日志。")
            process = target.Launch(launch, error)
            if process.IsValid() and process.GetProcessID() > 1:
                owned_pid = int(process.GetProcessID())
                emit("launched", type="launched", text="本次工作台进程已启动。")
            if error.Fail() or not process.IsValid() or process.GetProcessID() <= 1:
                raise RuntimeError("启动应用失败：" + (error.GetCString() or "未知错误"))
        if attach_pid is not None:
            emit("launched", type="launched", text="已附加本次工作台启动的模拟器进程。")
        emit("log", text="已连接本次工作台启动的调试进程；等待 main。\n")

        stopped_states = (lldb.eStateStopped, lldb.eStateCrashed, lldb.eStateSuspended)
        terminal_states = (lldb.eStateExited, lldb.eStateDetached, lldb.eStateUnloaded, lldb.eStateInvalid)
        pending = b""
        last_stop = None
        initial_stop = True
        startup_deadline = time.monotonic() + 30
        step_deadline = pause_deadline = None
        session_deadline = time.monotonic() + 300

        def authorized():
            if not process.IsValid() or int(process.GetProcessID()) != owned_pid:
                raise RuntimeError("调试进程身份不再有效，停止接收控制命令。")

        def checked(result, operation):
            if result is not None and hasattr(result, "Fail") and result.Fail():
                raise RuntimeError(operation + "失败：" + (result.GetCString() or "未知错误"))

        def selected_thread():
            threads = [process.GetThreadAtIndex(i) for i in range(process.GetNumThreads())]
            meaningful = [t for t in threads if t.IsValid() and t.GetStopReason() not in (lldb.eStopReasonNone, lldb.eStopReasonInvalid)]
            thread = meaningful[0] if meaningful else process.GetSelectedThread()
            if not thread.IsValid() and threads:
                thread = threads[0]
            if not thread.IsValid():
                raise RuntimeError("停止状态中没有可用线程。")
            process.SetSelectedThread(thread)
            return thread

        def snapshot(thread):
            frame = thread.GetFrameAtIndex(0)
            file, line, local = _frame_location(frame, root)
            source, start = _source_excerpt(local, line)
            stack = []
            for index in range(min(thread.GetNumFrames(), 40)):
                item = thread.GetFrameAtIndex(index)
                name, number, _ = _frame_location(item, root)
                stack.append("#{} {}{}".format(index, item.GetFunctionName() or item.GetDisplayFunctionName() or "<无符号>", " at {}:{}".format(name, number) if name else ""))
            locals_text = []
            # Xcode 26 LLDB may crash in ObjCLanguageRuntime::GetRuntimeType
            # when fetching "self" after a StepOut. Keep the stack and source.
            fn = frame.GetFunctionName() or frame.GetDisplayFunctionName() or ""
            if local is None or not fn:
                locals_text.append("非项目栈帧，未展开局部变量。")
            elif "-[" in fn or "+[" in fn or fn.startswith("objc_"):
                locals_text.append("为兼容 Xcode 的 Objective-C 调试器，当前方法只显示源码和调用栈。")
            else:
                try:
                    variables = frame.GetVariables(True, True, False, True, lldb.eNoDynamicValues)
                    for index in range(min(variables.GetSize(), 40)):
                        value = variables.GetValueAtIndex(index)
                        locals_text.append("{} {} = {}".format(value.GetTypeName() or "?", value.GetName() or "?", _raw_value(value)))
                except Exception as exc:
                    locals_text.append("局部变量不可用：" + str(exc)[:250])
            emit("stop", file=file, line=line, func=frame.GetFunctionName() or frame.GetDisplayFunctionName() or "", reason=thread.GetStopDescription(1024) or "已停止", locals="\n".join(locals_text) or "<当前帧无可用局部变量；可能已被优化>", stack="\n".join(stack), source=source, sourceStart=start, thread=int(thread.GetThreadID()), stopId=int(process.GetStopID()))

        def tail_logs(drain=False):
            count = 0
            while drain or count < 16:
                data = log_file.read(65536)
                if not data:
                    break
                text = decoder.decode(data)
                if text:
                    emit("log", text=text)
                count += 1

        while True:
            authorized()
            event = lldb.SBEvent()
            while listener.GetNextEvent(event):
                event = lldb.SBEvent()
            tail_logs()
            now = time.monotonic()
            state = process.GetState()
            if state in terminal_states:
                tail_logs(True)
                emit("exit", text="应用已退出，退出码 {}。".format(process.GetExitStatus()) if state == lldb.eStateExited else "调试会话已分离或结束。")
                finished = True
                break
            if now > session_deadline:
                raise TimeoutError("调试会话已达到 300 秒上限。")
            if startup_deadline is not None and now > startup_deadline:
                raise TimeoutError("30 秒内未到达初始断点；请检查应用启动和调试符号。")
            if state in stopped_states:
                stop_id = int(process.GetStopID())
                if stop_id != last_stop:
                    thread = selected_thread()
                    at_main = thread.GetStopReason() == lldb.eStopReasonBreakpoint and any(thread.GetStopReasonDataAtIndex(i) == main_breakpoint.GetID() for i in range(0, thread.GetStopReasonDataCount(), 2))
                    reason = thread.GetStopReason()
                    signal_number = thread.GetStopReasonDataAtIndex(0) if reason == lldb.eStopReasonSignal and thread.GetStopReasonDataCount() else 0
                    function = thread.GetFrameAtIndex(0).GetFunctionName() or ""
                    boot_stop = reason in (lldb.eStopReasonNone, lldb.eStopReasonExec) or (reason == lldb.eStopReasonSignal and signal_number in (5, 17, 19)) or function in ("start", "_start", "_dyld_start")
                    last_stop = stop_id
                    if initial_stop and not at_main and boot_stop:
                        initial_stop = False
                        checked(process.Continue(), "从启动暂停继续")
                    else:
                        initial_stop = False
                        startup_deadline = step_deadline = pause_deadline = None
                        snapshot(thread)
            elif pause_deadline is not None and now > pause_deadline:
                raise TimeoutError("暂停请求在 10 秒内未完成。")
            elif step_deadline is not None and now > step_deadline:
                emit("error", text="单步在 15 秒内未停止，正在暂停；没有伪造单步结果。")
                checked(process.Stop(), "超时暂停")
                step_deadline = None
                pause_deadline = now + 10

            identity = commands_path.stat()
            if (identity.st_dev, identity.st_ino) != command_identity or identity.st_size < command_file.tell():
                raise RuntimeError("命令文件被替换或截断；结束会话。")
            pending += command_file.read(65536)
            if len(pending) > 1024 * 1024:
                raise ValueError("命令缓冲超过 1 MiB。")
            while b"\n" in pending:
                data, pending = pending.split(b"\n", 1)
                # Process identity is a session boundary, not a retryable command error.
                authorized()
                operation = None
                try:
                    command = json.loads(data.decode("utf-8"))
                    if not isinstance(command, dict) or set(command) - {"op", "file", "line"}:
                        raise ValueError("命令只接受 op、file、line。")
                    operation = command.get("op")
                    if operation not in ("next", "step", "out", "continue", "stop", "break", "pause"):
                        raise ValueError("不支持该调试命令。")
                    if operation == "stop":
                        _kill_owned(process, owned_pid, listener)
                        tail_logs(True)
                        emit("exit", text="已停止工作台启动的调试进程。")
                        finished = True
                        return
                    if operation == "break":
                        breakpoint(command)
                        continue
                    state = process.GetState()
                    if operation == "pause":
                        if state not in stopped_states:
                            checked(process.Stop(), "暂停")
                            pause_deadline = time.monotonic() + 10
                        else:
                            snapshot(selected_thread())
                        continue
                    if state not in stopped_states:
                        raise ValueError("程序仍在运行，请先暂停后再执行单步或继续。")
                    thread = selected_thread()
                    if operation == "continue":
                        checked(process.Continue(), "继续")
                        step_deadline = None
                    elif operation == "next":
                        thread.StepOver(lldb.eOnlyDuringStepping)
                        step_deadline = time.monotonic() + 15
                    elif operation == "step":
                        thread.StepInto(lldb.eOnlyDuringStepping)
                        step_deadline = time.monotonic() + 15
                    else:
                        thread.StepOut()
                        step_deadline = time.monotonic() + 15
                    emit("log", text="已执行 {}，等待真实停止事件。\n".format(operation))
                except (ValueError, RuntimeError, OSError, json.JSONDecodeError) as error:
                    authorized()
                    current_state = process.GetState()
                    if operation not in ("break", "pause", "continue", "next", "step", "out") or current_state in terminal_states:
                        raise
                    emit("error", text=str(error), recoverable=True, command=operation,
                         state="stopped" if current_state in stopped_states else "running")
            time.sleep(0.1)
    except BaseException as error:
        if emit is not None:
            try:
                emit("error", text=str(error))
            except OSError:
                pass
        else:
            raise
    finally:
        cleanup_error = None
        if process is not None and owned_pid and process.IsValid() and int(process.GetProcessID()) == owned_pid and process.GetState() not in (lldb.eStateExited, lldb.eStateDetached, lldb.eStateUnloaded, lldb.eStateInvalid):
            try:
                _kill_owned(process, owned_pid, listener)
            except BaseException as error:
                cleanup_error = str(error)
        if emit is not None and not finished:
            try:
                if cleanup_error:
                    emit("error", text=cleanup_error)
                emit("exit", text="调试会话结束，进程退出未确认。" if cleanup_error else "调试会话已清理，仅处理本次工作台启动的目标。")
            except OSError:
                pass
        # This is a private one-shot LLDB process. Let the driver drain pending
        # stop notifications before it destroys the target on exit.
        debugger.SetAsync(original_async)
        for handle in (command_file, log_file):
            if handle is not None:
                handle.close()
        if event_fd is not None:
            os.close(event_fd)
