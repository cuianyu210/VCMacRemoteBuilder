// VC: assistant output stays text. Only native tickets reach the action dispatcher.
const vc = {busy:false, dispatching:false, streaming:null, plan:null, timer:null, logs:[], attached:[], task:null, chip:null, saveUser:null, authSaved:false, authBound:'', command:false};
const $node=(tag,cls='',text='')=>{const n=document.createElement(tag);if(cls)n.className=cls;if(text)n.textContent=text;return n};
function tinyButton(title,click,cls='text'){
 const b=$node('button',cls,title);b.type='button';b.onclick=click;return b;
}
function buddy(el,mood='idle'){
 // Original VC micro-terminal, with a V ear, antenna and two little boots.
 const eyes=({ok:'M6 8h2V7h1V6h1v3H6zM15 8h2V7h1V6h1v3h-4z',error:'M6 6h2v1h2v2H8V8H6zM19 6h-2v1h-2v2h2V8h2z',thinking:'M6 7h4v2H6zM16 6h2v3h-2z',working:'M7 6h2v3H7zM15 7h4v2h-4z'})[mood]||'M7 6h2v3H7zM16 6h2v3h-2z';
 const face=mood==='ok'?'M10 10h5v1h-1v1h-3v-1h-1z':mood==='error'?'M11 10h3v1h-3z':'M11 10h1v1h1v-1h1v1h-1v1h-1v-1h-1z';
 const ns='http://www.w3.org/2000/svg',svg=document.createElementNS(ns,'svg');
 const path=(d,c='',k='')=>{const p=document.createElementNS(ns,'path');p.setAttribute('d',d);if(c)p.setAttribute('fill',c);if(k)p.setAttribute('class',k);svg.appendChild(p)};
 svg.setAttribute('viewBox','0 0 25 18');
 path('M4 1h2v1h2v1h9V2h2V1h2v4h1v2h2v4h-2v2h-2v2h-2v2h-4v-2h-3v2H7v-2H5v-2H3v-2H1V7h2V5h1z');
 path('M6 5h13v1h1v5h-1v1H6v-1H5V6h1z','#10261a');
 path(eyes,'','blink');path(face);
 path('M4 8h1v2H4zM20 8h1v2h-1zM8 13h9v1H8z','#4ab96d');
 path('M4 1h2v1H4zM19 1h2v1h-2zM2 7h1v2H2zM22 7h1v2h-1z','#ceffce');
 el.dataset.mood=mood;el.replaceChildren(svg);return el;
}
function mascot(state){buddy($('mascot'),state);buddy($('smallVC'),state)}
function chatEnd(force=false){
 const t=$('transcript');const atEnd=t.scrollHeight-t.scrollTop-t.clientHeight<135;
 if(force||atEnd)requestAnimationFrame(()=>{t.scrollTop=t.scrollHeight});
}
function textFormat(node,str){
 // No innerHTML, external links, inline events or executable snippets in responses.
 node.replaceChildren();
 for(const [i,part] of str.split('\x60\x60\x60').entries()){
   if(i%2){node.append($node('pre','',part.replace(/^[A-Za-z0-9+-]*\n/,'')));continue}
   for(const p of part.split(/(\*\*[^*\n]+\*\*|\x60[^\x60\n]+\x60)/g)){
     if(p.startsWith('**')&&p.endsWith('**'))node.append($node('strong','',p.slice(2,-2)));
     else if(p.startsWith('\x60')&&p.endsWith('\x60'))node.append($node('code','',p.slice(1,-1)));
     else node.append(document.createTextNode(p))
   }
 }
}
async function copyPlain(text){
 try{await navigator.clipboard.writeText(text);toast('已复制')}catch{
   const a=$node('textarea');a.value=text;a.style.cssText='position:fixed;left:-9999px';document.body.appendChild(a);a.select();
   try{toast(document.execCommand('copy')?'已复制':'请直接选中文字复制')}finally{a.remove()}
 }
}
function say(text,who='author',mood='idle',origin=''){
 $('greeting').hidden=true;
 const line=$node('article','msg '+who),body=$node('div','body'),words=$node('div','words');
 let icon,meta;
 if(who!=='user'){
   icon=buddy($node('span','buddy'),mood);line.append(icon);
   meta=$node('div','meta','VC');
   if(origin)meta.append($node('span','dim',origin));
   meta.append(tinyButton('复制',()=>copyPlain(words.textContent)));
   body.append(meta);
   textFormat(words,text)
 }else words.textContent=text;
 body.append(words);line.append(body);$('transcript').append(line);
 const items=$('transcript').querySelectorAll('.msg');if(items.length>170)items[0].remove();
 chatEnd(true);return {line,body,words,icon,meta};
}
function resetConversation(){
 retireRestore();
 $('clipList').replaceChildren();$('clipSite').textContent='';
 if($('clipDialog').open)$('clipDialog').close();
 vc.attached=[];vc.logs=[];vc.task=null;vc.streaming=null;vc.busy=false;vc.dispatching=false;
 $('transcript').replaceChildren($('greeting'));$('greeting').hidden=false;
 $('draft').value='';$('draft').style.height='auto';renderAttachment();paintChat();mascot('idle')
}
function paintChat(){
 const waiting=!!vc.plan||!!vc.saving,pending=vc.dispatching,working=vc.busy;
 // The bridge is asynchronous: an action ticket may already exist in Rust
 // before the WebView receives it. Lock only this dispatch window, not a model reply.
 const manualLocked=waiting||pending;
 for(const el of document.querySelectorAll('[data-lock]'))el.disabled=!!active||manualLocked;
 if(!active)$('build').disabled=manualLocked;
 $('outputs').disabled=manualLocked;
 const button=$('chatSend');
 button.disabled=waiting||pending||(!working&&!$('draft').value.trim());button.classList.toggle('wait',working);
 button.title=pending?'正在核对指令':working?'停止回答':'发送 (Enter)';button.setAttribute('aria-label',button.title);
 button.querySelector('path').setAttribute('d',working?'M6 6h12v12H6z':'M12 20V4m-7 7 7-7 7 7');
 $('draft').disabled=waiting||pending;$('draft').placeholder=waiting?'请先处理上面的操作卡…':pending?'正在核对指令…':'告诉我你想做什么…';
 $('inputHint').textContent=pending?'正在核对指令…':working?'停止回答':'Enter 发送';
 for(const id of ['pastButton','newChat','modelMenu','clip','aiEntry'])$(id).disabled=waiting||working;
 if(active)for(const id of ['pastButton','newChat','modelMenu'])$(id).disabled=true;
 if(!active) {for(const id of ['pick','sample'])$(id).disabled=waiting||pending||working;}
 $('modelName').textContent=aiSavedProfile?.model||'接入 AI';
 $('modelMenu').classList.toggle('ready',!!aiSavedProfile);
 $('modelMenu').title=aiSavedProfile?aiSavedProfile.model+' · '+aiSavedProfile.base:'设置模型或自定义中转站';
}
function chatPane(name){
 $('conversation').hidden=name!=='chat';$('chatTab').setAttribute('aria-selected',name==='chat');
 $('copy').hidden=name!=='output';$('clear').hidden=name!=='output';$('chatIcons').hidden=name!=='chat';
 if(name==='chat')chatEnd(true);
}
function renderAttachment(){
 $('attachmentLine').hidden=!vc.attached.length;
 $('attachment').textContent='附 '+vc.attached.length+' 条脱敏报错 · 点此查看'
}
function taskStart(a){
 retireRestore();
 vc.task?.fullLog?.remove();
 vc.task?.openFolder?.remove();
 const hints={build:'交给我。构建结束后，产物会回到 Windows。',list:'我先列出本次要同步的文件，不会上传。',doctor:'我来检查 Mac 连接和工具链。',sync:'正在核对变动，只传有变化的文件。',preview:'我来启动 Debug 预览。',debug:'启动调试器。命中断点后，会切到调试现场。',logs:'我来收集这次运行的输出。',devices:'正在读取 Mac 能看到的设备。',deploy:'先构建并核对签名，安装前会再请你确认。',siminstall:'我来构建模拟器版本，安装后会核对应用。'};
 const msg=say(hints[a]||labels[a],'author','working','任务');
 const card=$node('div','receipt'),track=$node('div','track'),step=$node('strong','',labels[a]||a),r=$node('span','stamp','进行中');
 track.append(step,$node('div','gap'),r);card.append(track);
 const title=$node('p','',a==='doctor'||a==='devices'?cfg.host+':'+cfg.port:shortProject(cfg)+' · '+targetName(cfg,a));
 card.append(title);
 const trail=$node('p',''),details=$node('details'),sum=$node('summary','','查看实时日志'),pre=$node('pre');
 details.append(sum,pre);card.append(trail,details);msg.body.append(card);
 if(a==='list'||a==='doctor')details.open=true;
 vc.task={...msg,card,step,r,trail,pre,details,sum,current:a};
 vc.attached=[];vc.logs=[];renderAttachment();mascot('working');chatEnd(true)
}
function taskLog(text){
 const t=vc.task;if(!t||t.done)return;
 const bottom=t.pre.scrollHeight-t.pre.scrollTop-t.pre.clientHeight<60;
 t.pre.append(document.createTextNode(text));
 if(t.pre.textContent.length>44000||t.pre.childNodes.length>400)t.pre.textContent=raw.slice(-35000);
 if(t.details.open&&bottom)t.pre.scrollTop=t.pre.scrollHeight;
 const delta=text.match(/\[增量\][^\n]+/);if(delta)t.trail.textContent=delta[0].replace('[增量]','已比对：');
 if(text.includes('[回传]'))t.step.textContent='取回并校验';
 else if(text.includes('[sync]'))t.step.textContent=t.current==='sync'?'同步完成':(t.current==='build'?'构建中':labels[t.current]);
 else if(text.includes('[增量]'))t.step.textContent='同步中';
 else if(text.includes('[预览]'))t.step.textContent='查看启动日志';
}
function taskEnd(m){
 const t=vc.task;if(!t||t.done)return;
 t.done=true;
 const vibe=m.cancelled?'idle':m.ok?'ok':'error';
 mascot(vibe);buddy(t.icon,vibe);
 t.r.textContent=(m.cancelled?'已取消':m.ok?'完成':'失败')+' · '+Number(m.seconds||0).toFixed(1)+' s';
 t.step.textContent=labels[m.action]||'任务';
 t.sum.textContent='查看本次日志';
 const fail=String(m.error||'').trim().split('\n')[0].slice(0,195);
 if(m.cancelled)t.words.textContent='这次任务已取消。';
 else if(m.ok){
   const answers={doctor:'连上了，Mac 的环境检查通过。',build:'打包好了，产物已取回并校验。',list:'清单在下面，确认后再同步。',sync:'已同步，Windows 的源文件没动。',debug:'调试会话已结束。',preview:'预览已启动，到 Mac 上看效果吧。',logs:'这次运行的输出已经收好了。',devices:'设备查询已结束，安装面板里可以查看。'};
   t.words.textContent=answers[m.action]||installedStatus||'任务已结束。';
   if(m.dir){ const b=tinyButton('打开产物目录',()=>$('outputs').click(),'toolLink');t.card.append(b);b.title=m.dir;t.openFolder=b;}
 }else{
   t.card.classList.add('bad');t.words.textContent='这次没跑通。'+fail;
   t.card.append(tinyButton('选几行报错给 VC',()=>{showPane('chat');openClip(t.pre.textContent+'\n'+fail);},'toolLink'));
 }
 t.fullLog=tinyButton('查看终端',()=>showPane('output'),'toolLink');
 t.card.append(t.fullLog);
 if(t.plan)offerRestore(t.card,t.plan);
 if(pane==='chat')chatEnd(true);
}
function targetName(c,a=''){
 const typ=modes[c.kind]?.title||c.kind;
 if(['preview','logs','debug','siminstall','deploy'].includes(a))return (a==='deploy'?'iOS 真机':a==='siminstall'||c.kind.startsWith('ios')?'iOS 模拟器':'Mac 桌面')+' · Debug';
 return [typ,c.kind.startsWith('ios')?(c.ios_min?'iOS '+c.ios_min:'工程版本'):c.arch+' · macOS '+c.min_os,c.profile,c.jobs+' 路'].join(' · ');
}
function shortProject(c){return c.project?.split(/[\\/]/).filter(Boolean).pop()||'未选项目'}
function flash(el){
 if(!el)return;
 el.classList.add('agentMark');el.scrollIntoView({block:'nearest'});
 clearTimeout(el._vcHighlight);el._vcHighlight=setTimeout(()=>el.classList.remove('agentMark'),3500)
}
// Only restore build parameters. Never undo destination, account or remote state.
const buildFields=[['kind','目标'],['arch','架构'],['min_os','最低 macOS'],['ios_min','最低 iOS'],['jobs','并行'],['profile','配置']];
function retireRestore(){
 if(vc.restore){vc.restore.button.remove();vc.restore=null}
}
function offerRestore(card,p){
 if(!p.diff.length)return;
 retireRestore();
 const snapshot=JSON.stringify(cfg);
 const button=tinyButton('恢复上次参数',()=>{
   if(active||vc.busy||vc.plan||vc.saving)return toast('请先结束当前操作。');
   if(vc.restore?.button!==button||JSON.stringify(cfg)!==snapshot){
      button.remove();return toast('设置已变化，不能再恢复旧参数。')
   }
   const corrected=structuredClone(cfg);
   for(const [k] of p.diff)corrected[k]=p.before[k];
   vc.saving=corrected;button.disabled=true;paintChat();post('save',{cfg:corrected})
 },'toolLink');
 button.title='只恢复刚才修改的构建参数，不撤销远端操作或删除产物。';
 vc.restore={button,card};card.append(button)
}
function showPlan(m){
 vc.busy=false;const before=structuredClone(cfg);
 const dest=normalize(m.cfg),message=say(m.summary,'author','thinking','操作预览');
 const box=$node('div','ticket'),delta=$node('div','values'),desc=$node('p'),buttons=$node('div','row');
 const diff=buildFields.filter(([k])=>before[k]!==dest[k]);
 const plan=vc.plan={m,before,dest,box,message,clicking:false,desc,diff,expanded:$('advanced').open};
 const action=m.action;
 const caution=action==='build'||action==='sync'||['preview','logs','debug'].includes(action);
 const target=$node('p','',action==='doctor'?dest.user+'@'+dest.host+':'+dest.port:shortProject(dest)+' · '+targetName(dest,action));
 target.title=dest.project;box.append(target);
 const value=(k,x)=>k==='kind'?(modes[x]?.title||x):x||'默认';
 delta.textContent=diff.map(([k,name])=>name+' '+value(k,before[k])+' → '+value(k,dest[k])).join('  /  ');
 if(diff.length)box.append(delta);
 if(caution){
   box.append($node('p','',dest.project+' → '+dest.user+'@'+dest.host+':'+dest.port));
   box.append($node('p','', '按上传清单增量更新远端镜像'+(action==='sync'?'。':'，并运行项目构建脚本。')));
 }
 const ok=tinyButton(m.confirm?'确认操作':'立即执行',()=>commitPlan(true),'primary'),no=tinyButton('取消',()=>discardPlan('已取消，参数已恢复。'),'');
 buttons.append(ok,no);box.append(desc,buttons);message.body.append(box);
 // Preview controls but never change the real configuration until Rust accepts the ticket.
 const old=cfg;cfg=dest;render();cfg=old;
 if(diff.some(([k])=>['min_os','arch','ios_min','jobs'].includes(k)))$('advanced').open=true;
 for(const [k] of diff)flash($(k==='profile'?dest.profile:k==='ios_min'?'iosmin':k==='min_os'?'minos':k==='jobs'?'advanced':k));
 flash($(action==='installPanel'?'installDevice':action==='logs'?'runtimeLogs':action==='settings'?'advanced':action));
 for(const el of document.querySelectorAll('[data-lock],#build,#outputs'))el.disabled=true;
 const ms=performance.now();let filled=0,last=ms;
 function tick(){
   if(vc.plan!==plan||plan.clicking)return;
   const now=performance.now();
   if(now-ms>115000){discardPlan('操作卡已过期，未执行。');return}
   const area=$('transcript').getBoundingClientRect(),row=buttons.getBoundingClientRect();
   const visible=!document.hidden&&document.hasFocus()&&!document.querySelector('dialog[open]')&&pane==='chat'&&row.top>=area.top&&row.bottom<=area.bottom+1;
   if(visible)filled+=Math.min(now-last,250);
   last=now;
   desc.textContent=m.confirm?'等待你确认，不会自动执行。':visible?(Math.max(1,Math.ceil((4000-filled)/1000))+' 秒后执行 · Esc 取消'):'倒计时已暂停，回到操作卡后继续。';
   if(!m.confirm&&visible&&filled>=4000)commitPlan(false)
 }
 vc.timer=setInterval(tick,100);tick();paintChat();chatEnd(true)
}
function commitPlan(click){
 const p=vc.plan;if(!p||p.clicking)return;
 if(JSON.stringify(cfg)!==JSON.stringify(p.before)){discardPlan('项目或设置有变化，未执行。');return}
 p.clicking=true;clearInterval(vc.timer);p.box.querySelectorAll('button').forEach(b=>b.disabled=true);p.desc.textContent='核对中…';
 post('aiCommit',{id:p.m.id,before:p.before,click})
}
function endPreview(){
 clearInterval(vc.timer);
 $('advanced').open=vc.plan.expanded;
 vc.plan=null;document.querySelectorAll('[data-lock],#build,#outputs').forEach(el=>el.disabled=false);
 document.querySelectorAll('.agentMark').forEach(n=>n.classList.remove('agentMark'));paintChat()
}
function discardPlan(reason){
 const p=vc.plan;if(!p||p.clicking)return;
 post('aiDiscard');cfg=p.before;render();endPreview();p.box.replaceChildren($node('p','',reason));buddy(p.message.icon,'idle');
 $('draft').focus()
}
function didCommit(m){
 const p=vc.plan;if(!p||m.id!==p.m.id)return;
 retireRestore();
 cfg=normalize(m.cfg);render();endPreview();
 p.box.replaceChildren($node('p','',m.action==='settings'?'正在保存设置…':m.action==='installPanel'?'请在安装面板里选择目标。':m.action==='outputs'?'已请求打开目录。':'已提交 · '+targetName(cfg,m.action)));
 buddy(p.message.icon,'idle');
 if(m.action==='settings'){vc.saveUser=p;flash($('advanced'));return}
 if(['outputs','installPanel'].includes(m.action))return;
 if(m.action==='debug'){clearDebugger();debugPhase='starting';showPane('debug')}else showPane('chat');
 clearLog();lock(m.action);status(labels[m.action]+'中','busy');
 vc.task.plan={diff:p.diff,before:p.before};
 if(m.action==='doctor')connect('正在检查','checking');
 if(!cfg.batch&&!cfg.remember_password&&m.action!=='list')append('如需登录，请在 OpenSSH 窗口输入密码。\n');
 flash($(m.action==='logs'?'runtimeLogs':m.action))
}
function openClip(log){
 if(!aiSavedProfile){toast('先设置一个模型，再选择要发送的报错。');aiSettingsOpen();return}
 if(vc.busy||vc.plan)return;
 post('aiExcerpt',{raw:log.slice(-14000)})
}
function clipList(lines){
 if(!aiSavedProfile)return;
 vc.logs=lines;vc.attached=[];
 renderAttachment();const list=$('clipList');list.replaceChildren();
 $('clipSite').textContent='本次发送至 '+aiSavedProfile.base+' · '+aiSavedProfile.model;
 if(!lines.length){toast('当前没有适合附加的错误行。你也可以手动摘录问题。');return}
 lines.forEach((s,i)=>{const l=$node('label'),box=$node('input');box.type='checkbox';box.value=i;l.append(box,document.createTextNode(s));list.append(l)});
 $('clipDialog').showModal()
}
function historyShow(list){
 const panel=$('pastList');panel.replaceChildren();
 if(!list.length)panel.append($node('p','hint','还没有对话。先告诉 VC 你想做什么吧。'));
 $('pastPurge').hidden=!list.length;$('pastPurge').textContent='清空当前历史';delete $('pastPurge').dataset.armed;
 for(const t of list){
  const row=$node('div','row'),b=tinyButton('',()=>post('aiRead',{id:t.id}),'resume');
  b.append($node('strong','',t.title),$node('small','',new Date(t.updated).toLocaleString()));
  const d=tinyButton('删除',()=>removeThread(d,t.id),'text danger');
  row.append(b,d);panel.append(row)
 }
 if(!$('past').open)$('past').showModal()
}
function removeThread(el,id){
 if(el.dataset.armed!=='yes'){
   el.dataset.armed='yes';el.textContent=id?'确认删除':'确认清空当前项目历史';
   setTimeout(()=>{delete el.dataset.armed;el.textContent=id?'删除':'清空当前历史'},4000);return
 }
 post('aiDelete',{id,confirmed:true})
}
function submitChat(){
 if(vc.plan||vc.saving||vc.dispatching)return;
 if(vc.busy){post('aiCancel');return}
 const text=$('draft').value.trim();if(!text)return;
 if(/(?:\b(?:sk-|ghp_|github_pat_)\S{7,}|BEGIN .{0,30}PRIVATE KEY|(?:password|authorization|api[ _-]?key|密码|密钥|口令)\s*[:=：]\s*\S+)/i.test(text)){
   toast('像是密码或密钥，请放到设置里，不要粘贴到对话。');return
 }
 if(text.length>4000){toast('请把消息缩短到 4000 个字以内。');return}
 // A broken target must not prevent asking how to fix it. Native code validates
 // the requested target before creating any executable action ticket.
 const attach=vc.attached.slice();vc.attached=[];renderAttachment();
 const user=say(text,'user');if(attach.length)user.body.append($node('div','dim','已选 '+attach.length+' 条脱敏报错'));
 $('draft').value='';$('draft').style.height='auto';showPane('chat');vc.busy=true;vc.dispatching=true;paintChat();mascot('thinking');
 post('aiSend',{cfg,text,attach})
}
function chatEvent(m){
 if(['aiStart','aiAnswer','aiFinal','aiError','aiPlan','aiDebug'].includes(m.op))vc.dispatching=false;
 if(['aiProfile','aiSettingsError','aiTested'].includes(m.op)){
    aiSettingsReceive(m);
    if(m.op==='aiProfile'){
      if(m.saved||m.cleared){vc.logs=[];vc.attached=[];$('clipList').replaceChildren();renderAttachment()}
      if(m.changed||m.cleared){resetConversation();clearLog();toast('已隔离旧对话，新接口从空白会话开始。')}
      paintChat();
    }
    return
 }
 if(m.op==='aiNotice'){
   if(vc.dispatching){vc.dispatching=false;vc.busy=false;paintChat();mascot('error');say(m.text,'author','error','未执行')}
   else toast(m.text);
   return
 }
 if(m.op==='aiStart'){vc.streaming=say('让我看看…','author','thinking',aiSavedProfile?.model||'AI');vc.full='';paintChat();return}
 if(m.op==='aiDelta'){
   if(vc.streaming){
     vc.full+=m.text;const node=vc.streaming.words;
     if(!node.dataset.started){node.textContent='';node.dataset.started='true'}
     node.append(document.createTextNode(m.text));chatEnd()
   }
   return
 }
 if(m.op==='aiError'){
   if(vc.plan){const p=vc.plan;cfg=p.before;endPreview();render();p.box.replaceChildren($node('p','warn','没有执行。'));buddy(p.message.icon,'error')}
   vc.busy=false;paintChat();mascot('error');say(m.text,'author','error');return
 }
 if(m.op==='aiPlan'){showPlan(m);return}
 if(m.op==='aiCommitted'){didCommit(m);return}
 if(m.op==='aiOpenInstall'){openDevices();return}
 if(m.op==='aiHistory'){historyShow(m.items);return}
 if(m.op==='aiExcerpt'){clipList(m.lines);return}
 if(m.op==='aiOpened'){
    if($('past').open)$('past').close();
    resetConversation();showPane('chat');
    for(const r of m.messages)say(r.content,r.role==='user'?'user':'author','idle','历史');
    $('draft').focus();return
 }
 if(m.op==='aiDebug'){
   vc.busy=false;paintChat();const key=({step:'dbgStep',out:'dbgOut',next:'dbgNext',continue:'dbgContinue',pause:'dbgPause'})[m.command];
   if(!key||$(key).disabled){say('当前调试状态不能执行这一步，先看看调试现场。');return}
   say('已请求「'+$(key).textContent+'」。等 LLDB 返回新的停点。');showPane('debug');flash($(key));$(key).click();return
 }
 if(m.op==='aiAnswer'||m.op==='aiFinal'){
   vc.busy=false;paintChat();mascot(m.ok===false?'error':'idle');
   if(vc.streaming){
      const t=vc.streaming;
      if(m.ok)textFormat(t.words,m.text);
      else{if(!vc.full)t.words.textContent='';t.body.append($node('div','warn',m.cancelled?'已停止，未保存这段回答。':m.text))}
      buddy(t.icon,m.ok?'idle':'error');vc.streaming=null;vc.full='';chatEnd(true)
   }else say(m.text,'author','idle','本地');
   return
 }
}
function sshBound(c){return [c.user,c.host.toLowerCase(),c.port].join('\n')}
function authFields(){return {host:$('host').value.trim(),user:$('user').value.trim(),port:Number($('port').value)}}
function matchLogin(){return vc.authSaved&&sshBound(authFields())===vc.authBound}
function sshUi(reset=false){
 resetReplace();
 const value=$('sshMode').value;
 if(reset)$('sshSecret').value='';
 const saved=matchLogin();
 $('passwordBox').hidden=value!=='saved';$('forgetPass').hidden=!vc.authStored;
 $('sshSecret').placeholder=saved?'已保存 · 留空沿用，输入新密码替换':'输入此 Mac 账户的登录密码';
 $('passwordNote').textContent=value==='saved'?(saved?'已为此账户保存登录密码。':'更换主机、端口或用户后，需重新填写密码。'):value==='key'?'仅使用已配置的密钥或 ssh-agent。':'每次登录时在 OpenSSH 窗口输入密码。';
 $('forgetPass').textContent='忘记已存密码';delete $('forgetPass').dataset.arm
}
function sshFill(c){$('sshMode').value=c.batch?'key':c.remember_password?'saved':'ask';sshUi(true)}
function resetReplace(){
 clearTimeout(vc.replaceTimer);vc.replaceConfirm=false;$('saveSettings').textContent='保存设置'
}
function generalSave(){
 if(vc.plan||active||vc.saving||vc.dispatching)return;
 const typed=$('sshMode').value==='saved'?$('sshSecret').value:'';
 if($('sshMode').value==='saved'&&!typed&&!matchLogin()){
    $('passwordNote').textContent='请输入这个账户的 Mac 登录密码，或改选交互登录。';$('sshSecret').focus();return
 }
 if(typed&&vc.authStored&&!vc.replaceConfirm){
    vc.replaceConfirm=true;$('saveSettings').textContent='确认替换并保存';
    $('passwordNote').textContent='本机只保存一份密码。再次点击将替换原来的记录。';
    vc.replaceTimer=setTimeout(()=>sshUi(),6000);return
 }
 const form=structuredClone(cfg);
 for(const k of ['host','user','devkit','output'])form[k]=$(k).value.trim();
 for(const k of ['port','jobs'])form[k]=Number($(k).value);
 form.artifacts=$('artifacts').value.split(/[;；]/).map(x=>x.trim()).filter(Boolean);
 form.batch=$('sshMode').value==='key';form.remember_password=$('sshMode').value==='saved';
 form.project_file=$('projectFile').value.trim();form.export_plist=$('exportPlist').value.trim()||'ExportOptions.plist';
 const replaceConfirmed=!!vc.replaceConfirm;
 resetReplace();retireRestore();vc.saving=form;$('sshSecret').value='';paintChat();
 post('save',{cfg:form,sshPassword:typed,replaceConfirmed})
}
function settingsSaved(m){
 if(m.assistant){
    if(vc.saveUser){
       const p=vc.saveUser;vc.saveUser=null;
       p.box.replaceChildren($node('p','','已保存。下次构建将使用这些参数。'));
       offerRestore(p.box,p);
    }
 }else if(vc.saving){
    cfg=vc.saving;vc.saving=null;render();
    if(vc.restore){
      vc.restore.card.append($node('p','','已恢复上次参数，远端任务和产物不变。'));
      retireRestore();flash($('advanced'));
    }else{
      connect('尚未检查');if($('modal').open)$('modal').close();toast('设置已保存。')
    }
 }
 vc.authSaved=!!m.sshSaved;vc.authStored=!!m.sshStored;vc.authBound=vc.authSaved?sshBound(cfg):'';
 paintChat()
}
$('sshMode').onchange=()=>sshUi(true);
$('sshSecret').oninput=()=>sshUi();
for(const k of ['host','user','port'])$(k).addEventListener('input',()=>sshUi(true));
$('modal').addEventListener('close',()=>{$('sshSecret').value='';resetReplace()});
$('forgetPass').onclick=()=>{
 if(vc.saving||active||vc.plan)return;
 if(!$('forgetPass').dataset.arm){
   $('forgetPass').dataset.arm='yes';$('forgetPass').textContent='确认忘记密码';
   setTimeout(()=>{delete $('forgetPass').dataset.arm;$('forgetPass').textContent='忘记已存密码'},4500);return
 }
 retireRestore();post('forgetPassword',{confirmed:true})
};
$('chatTab').onclick=()=>showPane('chat');
$('modelMenu').onclick=$('aiEntry').onclick=()=>{if($('modal').open)sshUi(true);aiSettingsOpen()};
$('pastButton').onclick=()=>post('aiHistory');
$('pastClose').onclick=()=>$('past').close();$('pastPurge').onclick=()=>removeThread($('pastPurge'),'');
$('newChat').onclick=$('pastNew').onclick=()=>post('aiNew');
$('clip').onclick=()=>openClip(raw);$('clipClose').onclick=()=>$('clipDialog').close();
$('clipNone').onclick=$('dropAttachment').onclick=()=>{vc.attached=[];renderAttachment();$('clipDialog').close()};
$('attachment').onclick=()=>$('clipDialog').showModal();
$('clipAccept').onclick=()=>{
 const chosen=Array.from($('clipList').querySelectorAll('input:checked'),n=>Number(n.value));
 if(chosen.length>12){$('clipSite').textContent='最多选 12 条报错。当前选了 '+chosen.length+' 条。';return}
 vc.attached=chosen;renderAttachment();$('clipDialog').close();
 if(vc.attached.length&&!$('draft').value.trim())$('draft').value='这次构建为什么失败？下一步该怎么改？';paintChat();$('draft').focus();
};
$('draft').oninput=()=>{const d=$('draft');d.style.height='auto';d.style.height=Math.min(d.scrollHeight,125)+'px';paintChat()};
$('draft').onkeydown=e=>{
 if(e.key==='Enter'&&!e.shiftKey&&!e.isComposing&&e.keyCode!==229){
   e.preventDefault();if(!e.repeat&&!vc.busy&&!vc.plan)submitChat()
 }
};
$('chatSend').onclick=submitChat;
for(const b of document.querySelectorAll('[data-prompt]'))b.onclick=()=>{$('draft').value=b.dataset.prompt;$('draft').focus();paintChat()};
window.addEventListener('keydown',e=>{if(e.key==='Escape'&&vc.plan){e.preventDefault();discardPlan('已取消，参数没有改变。')}});
mascot('idle');paintChat();showPane('chat');
