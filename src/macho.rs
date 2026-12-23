//! Read-only, bounded Mach-O verification of returned macOS artifacts.
use anyhow::{anyhow, bail, ensure, Context, Result};
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};

const CPU_X86_64: u32 = 0x0100_0007;
const CPU_ARM64: u32 = 0x0100_000c;
const LC_BUILD_VERSION: u32 = 0x32;
const LC_VERSION_MIN_MACOSX: u32 = 0x24;
const MAX_COMMANDS: u32 = 65_536;
const MAX_MEMBERS: usize = 250_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Version(u16, u8, u8);
impl Version {
    fn decode(v: u32) -> Self {
        Self((v >> 16) as u16, (v >> 8) as u8, v as u8)
    }
    fn parse(s: &str) -> Result<Self> {
        let p: Vec<_> = s.split('.').collect();
        ensure!(
            p.len() == 2 || p.len() == 3,
            "macOS 最低版本应为 major.minor 或 major.minor.patch"
        );
        ensure!(
            p.iter()
                .all(|v| !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit())),
            "macOS 最低版本格式无效：{s}"
        );
        let major = p[0].parse().context("macOS 主版本超出范围")?;
        let minor = p[1].parse().context("macOS 次版本超出范围")?;
        let patch = if p.len() == 3 {
            p[2].parse().context("macOS 补丁版本超出范围")?
        } else {
            0
        };
        ensure!(major > 0, "macOS 主版本不能为 0");
        Ok(Self(major, minor, patch))
    }
    fn text(self) -> String {
        if self.2 == 0 {
            format!("{}.{}", self.0, self.1)
        } else {
            format!("{}.{}.{}", self.0, self.1, self.2)
        }
    }
}

#[derive(Clone, Copy)]
enum Endian {
    Little,
    Big,
}
impl Endian {
    fn u32(self, b: &[u8]) -> u32 {
        let a = [b[0], b[1], b[2], b[3]];
        match self {
            Self::Little => u32::from_le_bytes(a),
            Self::Big => u32::from_be_bytes(a),
        }
    }
    fn u64(self, b: &[u8]) -> u64 {
        let a = [b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]];
        match self {
            Self::Little => u64::from_le_bytes(a),
            Self::Big => u64::from_be_bytes(a),
        }
    }
}

#[derive(Clone, Copy)]
struct Region {
    offset: u64,
    len: u64,
}
impl Region {
    fn sub(self, offset: u64, len: u64) -> Result<Self> {
        ensure!(
            offset.checked_add(len).is_some_and(|end| end <= self.len),
            "二进制偏移超出文件边界"
        );
        Ok(Self {
            offset: self.offset.checked_add(offset).context("二进制偏移溢出")?,
            len,
        })
    }
    fn read<const N: usize>(self, file: &mut File, offset: u64) -> Result<[u8; N]> {
        let r = self.sub(offset, N as u64)?;
        file.seek(SeekFrom::Start(r.offset))?;
        let mut out = [0; N];
        file.read_exact(&mut out).context("二进制文件不完整")?;
        Ok(out)
    }
}

#[derive(Default)]
struct Summary {
    objects: usize,
    min_os: Option<Version>,
    universal: bool,
    archive: bool,
}
impl Summary {
    fn absorb(&mut self, other: Self) {
        self.objects += other.objects;
        self.min_os = self.min_os.max(other.min_os);
        self.universal |= other.universal;
        self.archive |= other.archive;
    }
}

fn cpu_name(cpu: u32) -> String {
    match cpu {
        CPU_X86_64 => "x86_64".into(),
        CPU_ARM64 => "arm64".into(),
        7 => "i386".into(),
        12 => "arm".into(),
        18 => "ppc".into(),
        _ => format!("CPU 0x{cpu:08x}"),
    }
}

fn thin(
    file: &mut File,
    r: Region,
    endian: Endian,
    wide: bool,
    wanted: u32,
    floor: Option<Version>,
) -> Result<Summary> {
    let h = r.read::<28>(file, 0)?;
    let cpu = endian.u32(&h[4..]);
    ensure!(
        cpu == wanted,
        "架构不匹配：产物为 {}，期望 {}",
        cpu_name(cpu),
        cpu_name(wanted)
    );
    let header = if wide { 32_u64 } else { 28 };
    if wide {
        r.read::<4>(file, 28)?;
    }
    let count = endian.u32(&h[16..]);
    let size = endian.u32(&h[20..]) as u64;
    ensure!(
        count <= MAX_COMMANDS && size >= u64::from(count) * 8,
        "Mach-O load command 数量或长度无效"
    );
    r.sub(header, size)?;
    let end = header + size;
    let mut cursor = header;
    let mut deployment = None;
    for _ in 0..count {
        ensure!(
            cursor.checked_add(8).is_some_and(|p| p <= end),
            "Mach-O load command 被截断"
        );
        let head = r.read::<8>(file, cursor)?;
        let command = endian.u32(&head);
        let len = endian.u32(&head[4..]) as u64;
        ensure!(
            len >= 8 && len % 4 == 0 && cursor.checked_add(len).is_some_and(|p| p <= end),
            "Mach-O load command 长度无效"
        );
        let version = match command {
            LC_BUILD_VERSION => {
                ensure!(len >= 24, "LC_BUILD_VERSION 被截断");
                let b = r.read::<24>(file, cursor)?;
                let platform = endian.u32(&b[8..]);
                ensure!(
                    platform == 1,
                    "平台不匹配：LC_BUILD_VERSION platform={platform}，期望 macOS(1)"
                );
                let tools = endian.u32(&b[20..]) as u64;
                ensure!(
                    tools
                        .checked_mul(8)
                        .and_then(|n| n.checked_add(24))
                        .is_some_and(|n| n <= len),
                    "LC_BUILD_VERSION 工具表被截断"
                );
                Some(Version::decode(endian.u32(&b[12..])))
            }
            LC_VERSION_MIN_MACOSX => {
                ensure!(len >= 16, "LC_VERSION_MIN_MACOSX 被截断");
                let b = r.read::<16>(file, cursor)?;
                Some(Version::decode(endian.u32(&b[8..])))
            }
            0x25 | 0x2f | 0x30 => bail!("平台不匹配：产物使用 iOS/tvOS/watchOS 的最低版本命令"),
            _ => None,
        };
        if let Some(v) = version {
            ensure!(v.0 > 0, "Mach-O 最低 macOS 版本无效");
            if let Some(floor) = floor {
                ensure!(
                    v <= floor,
                    "部署版本不匹配：产物要求 macOS {}，高于所选 {}",
                    v.text(),
                    floor.text()
                );
            }
            deployment = deployment.max(Some(v));
        }
        cursor += len;
    }
    ensure!(cursor == end, "Mach-O load command 总长度不一致");
    ensure!(
        deployment.is_some(),
        "Mach-O 缺少 macOS 部署版本命令，无法确认平台与最低系统版本"
    );
    Ok(Summary {
        objects: 1,
        min_os: deployment,
        ..Default::default()
    })
}

fn fat(
    file: &mut File,
    r: Region,
    endian: Endian,
    wide: bool,
    wanted: u32,
    floor: Option<Version>,
    depth: u8,
) -> Result<Summary> {
    let header = r.read::<8>(file, 0)?;
    let count = endian.u32(&header[4..]);
    ensure!((1..=128).contains(&count), "通用 Mach-O 架构表数量无效");
    let width = if wide { 32_u64 } else { 20 };
    let table_end = 8 + width * u64::from(count);
    r.sub(0, table_end)?;
    let mut candidates = Vec::new();
    let mut ranges = Vec::new();
    let mut architectures = Vec::new();
    for index in 0..count {
        let position = 8 + width * u64::from(index);
        let (cpu, offset, len, align) = if wide {
            let b = r.read::<32>(file, position)?;
            (
                endian.u32(&b),
                endian.u64(&b[8..]),
                endian.u64(&b[16..]),
                endian.u32(&b[24..]),
            )
        } else {
            let b = r.read::<20>(file, position)?;
            (
                endian.u32(&b),
                u64::from(endian.u32(&b[8..])),
                u64::from(endian.u32(&b[12..])),
                endian.u32(&b[16..]),
            )
        };
        ensure!(
            offset >= table_end && len >= 4 && align < 64,
            "通用 Mach-O 分片范围无效"
        );
        ensure!(
            offset % (1_u64 << align) == 0,
            "通用 Mach-O 分片未按架构表对齐"
        );
        let slice = r.sub(offset, len)?;
        let end = offset + len;
        ensure!(
            !ranges.iter().any(|&(a, b)| offset < b && a < end),
            "通用 Mach-O 分片重叠"
        );
        ranges.push((offset, end));
        architectures.push(cpu_name(cpu));
        if cpu == wanted {
            candidates.push(slice);
        }
    }
    ensure!(
        !candidates.is_empty(),
        "架构不匹配：通用产物含 {}，缺少 {}",
        architectures.join(" / "),
        cpu_name(wanted)
    );
    let mut summary = Summary {
        universal: true,
        ..Default::default()
    };
    for slice in candidates {
        let parsed = inspect(file, slice, wanted, floor, depth + 1)?;
        ensure!(
            parsed.objects > 0,
            "通用 Mach-O 的目标分片不是可验证的 Mach-O 或静态库"
        );
        summary.absorb(parsed);
    }
    Ok(summary)
}

fn decimal(b: &[u8], what: &str) -> Result<u64> {
    let s = std::str::from_utf8(b)
        .with_context(|| format!("静态库 {what} 不是 ASCII"))?
        .trim();
    ensure!(
        !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()),
        "静态库 {what} 无效"
    );
    s.parse().with_context(|| format!("静态库 {what} 超出范围"))
}

fn archive(
    file: &mut File,
    r: Region,
    wanted: u32,
    floor: Option<Version>,
    depth: u8,
) -> Result<Summary> {
    let mut summary = Summary {
        archive: true,
        ..Default::default()
    };
    let mut cursor = 8;
    let mut members = 0;
    while cursor < r.len {
        members += 1;
        ensure!(members <= MAX_MEMBERS, "静态库成员数量超出限制");
        let h = r.read::<60>(file, cursor)?;
        ensure!(&h[58..] == b"`\n", "静态库成员头部损坏");
        let length = decimal(&h[48..58], "成员大小")?;
        let body = r.sub(cursor + 60, length)?;
        let name = std::str::from_utf8(&h[..16])
            .context("静态库成员名称无效")?
            .trim();
        let (offset, skip) = if let Some(ext) = name.strip_prefix("#1/") {
            let n = decimal(ext.as_bytes(), "扩展名称长度")?;
            ensure!(n <= length, "静态库扩展名称被截断");
            (n, false)
        } else {
            (
                0,
                name == "/" || name == "//" || name == "/SYM64/" || name.starts_with("__.SYMDEF"),
            )
        };
        if !skip && body.len > offset {
            let object = body.sub(offset, body.len - offset)?;
            summary.absorb(
                inspect(file, object, wanted, floor, depth + 1)
                    .with_context(|| format!("静态库成员 {name}"))?,
            );
        }
        cursor = cursor
            .checked_add(60)
            .and_then(|n| n.checked_add(length))
            .context("静态库成员偏移溢出")?;
        if cursor % 2 != 0 {
            ensure!(cursor < r.len, "静态库成员缺少偶数字节填充");
            cursor += 1;
        }
    }
    Ok(summary)
}

fn inspect(
    file: &mut File,
    r: Region,
    wanted: u32,
    floor: Option<Version>,
    depth: u8,
) -> Result<Summary> {
    ensure!(depth <= 8, "二进制容器嵌套过深");
    if r.len < 4 {
        return Ok(Summary::default());
    }
    let magic = r.read::<4>(file, 0)?;
    match magic {
        [0xcf, 0xfa, 0xed, 0xfe] => thin(file, r, Endian::Little, true, wanted, floor),
        [0xce, 0xfa, 0xed, 0xfe] => thin(file, r, Endian::Little, false, wanted, floor),
        [0xfe, 0xed, 0xfa, 0xcf] => thin(file, r, Endian::Big, true, wanted, floor),
        [0xfe, 0xed, 0xfa, 0xce] => thin(file, r, Endian::Big, false, wanted, floor),
        [0xca, 0xfe, 0xba, 0xbe] => fat(file, r, Endian::Big, false, wanted, floor, depth),
        [0xbe, 0xba, 0xfe, 0xca] => fat(file, r, Endian::Little, false, wanted, floor, depth),
        [0xca, 0xfe, 0xba, 0xbf] => fat(file, r, Endian::Big, true, wanted, floor, depth),
        [0xbf, 0xba, 0xfe, 0xca] => fat(file, r, Endian::Little, true, wanted, floor, depth),
        [0x7f, b'E', b'L', b'F'] => bail!("平台不匹配：检测到 ELF/Linux 二进制，不是 macOS 产物"),
        [b'M', b'Z', _, _] => bail!("平台不匹配：检测到 PE/MZ Windows 二进制，不是 macOS 产物"),
        [b'!', b'<', b'a', b'r'] if r.len >= 8 => {
            let h = r.read::<8>(file, 0)?;
            if h == *b"!<arch>\n" {
                archive(file, r, wanted, floor, depth)
            } else {
                Ok(Summary::default())
            }
        }
        [b'!', b'<', b't', b'h'] if r.len >= 8 => {
            ensure!(
                r.read::<8>(file, 0)? != *b"!<thin>\n",
                "不支持引用外部对象的 thin archive，无法独立验证取回产物"
            );
            Ok(Summary::default())
        }
        _ => Ok(Summary::default()),
    }
}

/// Verify extracted artifacts without executing them or trusting file extensions.
/// Universal files are accepted when their requested architecture slice is valid.
pub fn verify(root: &Path, arch: &str, min_os: &str) -> Result<Vec<String>> {
    let wanted = match arch {
        "arm64" => CPU_ARM64,
        "x86_64" => CPU_X86_64,
        _ => bail!("架构应为 arm64 或 x86_64"),
    };
    let floor = if min_os.is_empty() {
        None
    } else {
        Some(Version::parse(min_os)?)
    };
    ensure!(root.is_dir(), "产物目录不存在：{}", root.display());
    let mut paths = Vec::new();
    let entries = walkdir::WalkDir::new(root)
        .follow_links(false)
        .into_iter()
        .filter_entry(|e| {
            // dSYM is auxiliary DWARF data and may intentionally lack deployment commands.
            !e.file_type().is_dir() || !e.file_name().to_string_lossy().ends_with(".dSYM")
        });
    for entry in entries {
        let entry = entry.context("读取产物目录失败")?;
        if entry.file_type().is_symlink() {
            continue;
        }
        if entry.file_type().is_file() {
            paths.push(entry.into_path());
        }
    }
    paths.sort();
    let mut summaries = Vec::new();
    for path in paths {
        let rel: PathBuf = path.strip_prefix(root)?.into();
        // A Java class shares the 32-bit universal magic but is not a Mach-O container.
        if path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("class"))
        {
            continue;
        }
        let mut file =
            File::open(&path).with_context(|| format!("无法打开产物 {}", rel.display()))?;
        let len = file.metadata()?.len();
        let info = inspect(&mut file, Region { offset: 0, len }, wanted, floor, 0)
            .with_context(|| format!("产物校验失败：{}", rel.display()))?;
        if info.objects == 0 {
            continue;
        }
        let os = info
            .min_os
            .ok_or_else(|| anyhow!("无法确定产物的最低 macOS 版本"))?;
        let kind = match (info.archive, info.universal) {
            (true, true) => " · 通用静态库",
            (true, false) => " · 静态库",
            (false, true) => " · 通用文件目标分片",
            _ => "",
        };
        summaries.push(format!(
            "{} · {} · macOS {}{}",
            rel.display(),
            arch,
            os.text(),
            kind
        ));
    }
    if summaries.is_empty() {
        summaries.push(
            "未发现可验证的 Mach-O 产物；文本、元数据和辅助文件不能证明目标架构或 macOS 兼容性。"
                .into(),
        );
    }
    Ok(summaries)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn macho(cpu: u32, platform: u32, minimum: u32) -> Vec<u8> {
        let words = [
            0xfeedfacf_u32,
            cpu,
            0,
            2,
            1,
            24,
            0,
            0,
            LC_BUILD_VERSION,
            24,
            platform,
            minimum,
            minimum,
            0,
        ];
        words.into_iter().flat_map(u32::to_le_bytes).collect()
    }
    fn verify_bytes(bytes: &[u8], arch: &str, minimum: &str) -> Result<Vec<String>> {
        let dir = tempfile::tempdir()?;
        std::fs::write(dir.path().join("app"), bytes)?;
        verify(dir.path(), arch, minimum)
    }
    fn static_lib(object: &[u8]) -> Vec<u8> {
        let mut a = b"!<arch>\n".to_vec();
        let header = format!(
            "{:<16}{:<12}{:<6}{:<6}{:<8}{:<10}`\n",
            "sample.o/",
            0,
            0,
            0,
            "100644",
            object.len()
        );
        assert_eq!(header.len(), 60);
        a.extend_from_slice(header.as_bytes());
        a.extend_from_slice(object);
        if a.len() % 2 != 0 {
            a.push(b'\n');
        }
        a
    }
    #[test]
    fn thin_cpu_platform_and_floor() -> Result<()> {
        let binary = macho(CPU_ARM64, 1, 13 << 16);
        assert!(verify_bytes(&binary, "arm64", "13.0")?[0].contains("arm64 · macOS 13.0"));
        assert!(verify_bytes(&binary, "arm64", "14.0")?.len() == 1);
        assert!(verify_bytes(&binary, "x86_64", "").is_err());
        assert!(verify_bytes(&binary, "arm64", "12.9.9").is_err());
        assert!(verify_bytes(&macho(CPU_ARM64, 7, 13 << 16), "arm64", "").is_err());
        assert!(verify_bytes(&binary, "arm64", "13").is_err());
        assert!(verify_bytes(&binary, "arm64", "13.300").is_err());
        Ok(())
    }
    #[test]
    fn fat_and_archive_members() -> Result<()> {
        let a = macho(CPU_X86_64, 1, (10 << 16) | (15 << 8));
        let b = macho(CPU_ARM64, 1, 13 << 16);
        let mut fat = Vec::new();
        for v in [
            0xcafebabe_u32,
            2,
            CPU_X86_64,
            0,
            48,
            a.len() as u32,
            0,
            CPU_ARM64,
            0,
            48 + a.len() as u32,
            b.len() as u32,
            0,
        ] {
            fat.extend_from_slice(&v.to_be_bytes());
        }
        fat.extend_from_slice(&a);
        fat.extend_from_slice(&b);
        assert!(verify_bytes(&fat, "arm64", "13.0")?[0].contains("通用"));
        assert!(verify_bytes(&fat, "x86_64", "10.15")?[0].contains("macOS 10.15"));
        assert!(verify_bytes(&static_lib(&b), "arm64", "13.0")?[0].contains("静态库"));
        assert!(verify_bytes(&static_lib(&b), "x86_64", "").is_err());
        assert!(verify_bytes(&static_lib(&fat), "arm64", "13.0")?[0].contains("通用静态库"));
        Ok(())
    }
    #[test]
    fn malformed_and_other_platforms() -> Result<()> {
        assert!(verify_bytes(b"\x7fELFfake", "arm64", "").is_err());
        assert!(verify_bytes(b"MZfake", "arm64", "").is_err());
        assert!(verify_bytes(&macho(CPU_ARM64, 1, 13 << 16)[..40], "arm64", "").is_err());
        let mut missing = macho(CPU_ARM64, 1, 13 << 16);
        missing[32..36].copy_from_slice(&0x1b_u32.to_le_bytes());
        assert!(verify_bytes(&missing, "arm64", "").is_err());
        assert!(verify_bytes(b"plain text", "arm64", "")?[0].contains("未发现"));
        assert!(verify_bytes(b"!<thin>\n", "arm64", "").is_err());
        Ok(())
    }
    #[test]
    fn legacy_command_and_big_endian() -> Result<()> {
        let words = [
            0xfeedfacf_u32,
            CPU_X86_64,
            0,
            2,
            1,
            16,
            0,
            0,
            LC_VERSION_MIN_MACOSX,
            16,
            (10 << 16) | (13 << 8),
            14 << 16,
        ];
        let bytes: Vec<u8> = words.into_iter().flat_map(u32::to_be_bytes).collect();
        assert!(verify_bytes(&bytes, "x86_64", "10.13")?[0].contains("macOS 10.13"));
        Ok(())
    }
}
