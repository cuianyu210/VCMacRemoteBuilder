// All changes are scoped to the worker or its isolated per-target directory.
function targetSpec(arch, minOS) {
  if (!['x86_64','arm64'].includes(arch)) throw Error('请指定 arm64 或 x86_64 架构。');
  if (typeof minOS !== 'string' || !/^[1-9]\d?\.(?:0|[1-9]\d?)(?:\.(?:0|[1-9]\d?))?$/.test(minOS))
    throw Error('最低 macOS 版本格式应为 13.0 或 13.1.2。');
  const [major,minor]=minOS.split('.').map(Number);
  if (major<10 || (major===10 && minor<12)) throw Error('此工具要求 macOS 10.12 或更高版本。');
  if (arch==='arm64' && major<11) throw Error('Apple Silicon 的最低系统版本为 macOS 11.0。');
  const cpu=arch==='arm64'?'aarch64':'x86_64';
  return {arch,minOS,triple:cpu+'-apple-darwin',zig:cpu+'-macos.'+minOS,
          tag:arch+'-macOS'+minOS};
}

function prepareMacTarget({spec,kind,root,log}) {
  const f=require('node:fs'), p=require('node:path'), run=require('node:child_process').spawnSync;
  const e=process.env;
  const {arch,minOS,triple,zig,tag}=spec;
  const z=run('/usr/bin/which',['zig'],{encoding:'utf8'});
  const zigExe=z.status===0?z.stdout.trim():'';
  const canZig=p.isAbsolute(zigExe)&&f.existsSync(zigExe);
  const envName=triple.replaceAll('-','_');
  const envUp=envName.toUpperCase();
  e.MACOSX_DEPLOYMENT_TARGET=minOS;
  e.MACBUILD_ARCH=arch;
  e.ARCHS=arch;
  const opts=['-DCMAKE_OSX_ARCHITECTURES:STRING='+arch,
              '-DCMAKE_OSX_DEPLOYMENT_TARGET:STRING='+minOS];
  const hostArch=process.arch==='arm64'?'arm64':'x86_64';
  if(hostArch!==arch) opts.push('-DCMAKE_SYSTEM_NAME=Darwin','-DCMAKE_SYSTEM_PROCESSOR='+arch);
  log('[目标] macOS '+minOS+' · '+arch+'   /   编译机 '+hostArch+'\n');
  if(kind==='cargo'){
    const libdir=run('rustc',['--target',triple,'--print','target-libdir'],{encoding:'utf8'});
    if(libdir.status!==0 || !f.existsSync(libdir.stdout.trim()) ||
       !f.readdirSync(libdir.stdout.trim()).some(s=>/^libstd-.*\.rlib$/.test(s))) {
      throw Error('DevKit 缺少 '+triple+' 标准库。请在 Mac 激活 DevKit 后运行 rustup target add '+triple);
    }
  }
  const dir=p.join(root,'compiler-'+tag);
  if(!f.existsSync(dir)) f.mkdirSync(dir,{mode:0o700});
  if(!f.lstatSync(dir).isDirectory()) throw Error('编译器目录无效。');
  function driver(name, language) {
    const file=p.join(dir,name);
    // CMake and rustc may also set -arch; reject a conflicting request.
    const script=[
      '#!/bin/zsh -f',
      'set -eu',
      'typeset -a keep',
      'keep=()',
      'while (( $# )); do',
      '  case "$1" in',
      '    -arch) [[ "$2" = '+arch+' ]] || { print -u2 "Conflicting -arch: $2"; exit 2; }; shift 2 ;;',
      '    -mmacosx-version-min=*) shift ;;',
      '    *) keep+=("$1"); shift ;;',
      '  esac',
      'done',
      (canZig?"exec '"+zigExe.replaceAll("'","'\"'\"'")+"' "+language+' -target '+zig+' -mcpu=baseline':
        'exec /usr/bin/xcrun --sdk macosx '+(language==='cc'?'clang':'clang++')+' -arch '+arch+' -mmacosx-version-min='+minOS)+
        ' "$'+'{keep[@]}"',''].join('\n');
    if (f.lstatSync(file,{throwIfNoEntry:false})) {
      if(!f.lstatSync(file).isFile()) throw Error('编译脚本路径无效');
      if(f.readFileSync(file,'utf8')===script) return file;
    }
    const stage=file+'.'+process.pid+'.tmp';
    f.writeFileSync(stage,script,{mode:0o700,flag:'wx'});
    f.renameSync(stage,file);
    return file;
  }
  const cc=driver('cc','cc'), cxx=driver('cxx','c++');
  opts.push('-DCMAKE_C_COMPILER:FILEPATH='+cc,'-DCMAKE_CXX_COMPILER:FILEPATH='+cxx);
  if(canZig) opts.push('-DCMAKE_OSX_SYSROOT:STRING=');
  if(kind!=='cargo'||arch===hostArch){ e.CC=cc;e.CXX=cxx; }
  e['CC_'+envName]=cc;e['CXX_'+envName]=cxx;
  e['CARGO_TARGET_'+envUp+'_LINKER']=cc;
  if(kind==='ninja')log('[说明] 自定义 Ninja 规则须使用 CC、CXX 或 MACBUILD_ARCH；程序会检查返回的 Mach-O。\n');
  log('[工具链] '+(canZig?'Zig '+zig:'Apple Clang · '+arch)+'\n');
  return {cmake:opts,cargo:['--target',triple]};
}
