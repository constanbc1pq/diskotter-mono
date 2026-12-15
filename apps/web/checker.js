const el = id=>document.getElementById(id)
const zh=document.documentElement.lang.startsWith('zh')
const t=(a,b)=>zh?b:a
let initialLimits, active, pending, timer, result, selected, mediaURL, remuxJob
const mark={
  index_checked:t('The sample offsets fit inside the video data. Try playing a copy in another player. A decode check is still needed.','索引中的位置都落在媒体数据内。请用其他播放器试播副本，还需要解码验证。'),
  no_index:t('No movie index was found. Keep the original card and look for a second copy. This result alone cannot determine damage.','没有找到 moov 索引。请保留原卡并寻找其他副本，仅凭这点无法判断文件是否损坏。'),
  limit:t('Only a partial check was possible. The file or index exceeds the analysis limits.','超过文件或索引预算，只能做部分检查。请保留原文件。'),
  unknown_type:t('This file is empty or its container could not be recognized. Choose an MP4 or MOV copy.','文件为空或无法识别封装格式，请另选 MP4 或 MOV 副本。'),
  profile:t('The track format is outside the tested H.264 profile. Check the recording settings.','轨道格式超出当前 H.264 检查范围，请核对录制设置。'),
  fragmented:t('Fragmented MP4 is outside this check. Preserve the original segments.','暂不支持分段 MP4，请保留原始分段。'),
  sample_outside_media:t('A sample points outside the media data. Compare this copy with the original before editing it.','数据包指向媒体区之外，可能存在错拼。请保留原件并与其他副本比对。'),
  invalid_box:t('A block extends beyond its boundary. The copy may be cut short. Check its size against the original.','容器区块越界，副本可能被截断。请核对原文件大小。'),
  invalid_table:t('The track index is incomplete or inconsistent. Look for another copy or the original card.','轨道表缺失或互相矛盾。请查找其他副本或保留原卡。'),
  read_failed:t('A local read failed. Stop if the drive disconnects repeatedly.','本地读取失败。设备反复掉线时请停止读取。')
}
const statuses={
  structure_readable:t('Index readable','索引可读'),
  suspicious:t('Possible structural issue','结构可疑'),
  unsupported:t('Outside supported formats','暂不支持'),
  unchecked:t('Check inconclusive','无法确定'),
  partially_usable:t('Partial result','部分可用')
}
function size(n){
  n=Number(n)
  return n<1024?n+' B':n<1048576?(n/1024).toFixed(1)+' KiB':(n/1048576).toFixed(1)+' MiB'
}
function clear(message=''){
  if(!initialLimits)initialLimits=el('limits').textContent
  el('limits').textContent=initialLimits
  selected=null
  remuxJob?.stop()
  el('video').onerror=null
  el('video').pause()
  el('video').removeAttribute('src')
  el('video').load()
  if(mediaURL)URL.revokeObjectURL(mediaURL)
  mediaURL=null
  el('playback').hidden=el('player').hidden=true
  el('media-state').textContent=''
  clearTimeout(timer)
  active?.terminate()
  if(pending)URL.revokeObjectURL(pending)
  active=pending=result=null
  el('file').value=''
  el('status').textContent=message
  el('result').hidden=el('cancel').hidden=true
  el('reset').hidden=true
  el('choose').textContent=t('Choose a video','选择视频副本')
  el('tracks').replaceChildren()
  el('area').classList.remove('reading')
}
function show(report,file){
  clear()
  result=report
  selected=file
  el('playback').hidden=report.checks.structure!=='structure_readable'
  el('limits').hidden=el('remux').hidden=!copyEnabled||report.checks.structure!=='structure_readable'||file.size>33554432||report.container!=='MP4 / ISO BMFF'
  if(!el('remux').hidden){
    el('remux').hidden=true
    file.slice(0,48).arrayBuffer().then(b=>{
      if(file!==selected)return
      const view=new DataView(b)
      const n=view.getUint32(0)
      const front=n+8<=view.byteLength&&view.getUint32(n+4)===0x6d6f6f76
      if(!front)el('remux').hidden=false
      else el('limits').textContent=t('The index is already at the front.','索引已经位于文件开头。')
    }).catch(()=>{})
  }
  el('result').hidden=el('reset').hidden=false
  el('choose').textContent=t('Change file','更换文件')
  const state=report.checks.structure
  const code=report.findings[0].code
  el('result').dataset.state=state
  el('outcome').textContent=statuses[state]
  el('reason').textContent=mark[code]||report.findings[0].reason
  const add=(key,value)=>{
    const row=document.createElement('div')
    const dt=document.createElement('dt'),dd=document.createElement('dd')
    dt.textContent=key
    dd.textContent=value
    row.append(dt,dd)
    el('tracks').append(row)
  }
  add(t('Container','封装'),report.container||'—')
  add(t('Bytes read / total','已读 / 总大小'),size(report.coverage.bytes_read)+' / '+size(report.coverage.length))
  report.tracks.forEach(track=>{
    const dims=track.dimensions?.join(' × ')||''
    add(track.kind==='video'?t('Video','视频'):t('Audio','音频'),[track.codec,dims,(Number(track.duration_ms)/1000).toFixed(2)+' s'].filter(Boolean).join(' · '))
  })
  el('outcome').focus({preventScroll:true})
  el('result').scrollIntoView({block:'nearest'})
}
const fail=()=>clear(t('Could not run the local check. Try a current desktop browser.','无法启动本地检查，请尝试新版桌面浏览器。'))
function inspect(file){
  if(!file)return
  clear(t('Opening local index…','正在读取本地索引…'))
  el('area').classList.add('reading')
  el('cancel').hidden=false
  try{
    pending=URL.createObjectURL(new Blob([workerSource],{type:'text/javascript'}))
    const w=active=new Worker(pending)
    timer=setTimeout(fail,30000)
    let transferred=0
    w.onmessage=async({data})=>{
      if(w!==active)return
      if(data.range){
        const {off,n}=data.range
        if(!Number.isSafeInteger(off)||!Number.isInteger(n)||n<1||n>1048576||
           off<0||off+n>file.size||transferred+n>67108864){fail();return}
        transferred+=n
        try{
          const bytes=await file.slice(off,off+n).arrayBuffer()
          if(w===active)w.postMessage(bytes,[bytes])
        }catch{if(w===active)w.postMessage(null)}
        return
      }
      if(data.progress)el('status').textContent=t('Checking index · ','正在检查索引 · ')+size(data.progress)
      else if(data.report)show(data.report,file)
      else fail()
    }
    w.onerror=()=>{if(w===active)fail()}
    w.postMessage(file)
  }catch{fail()}
}
el('choose').onclick=()=>el('file').click()
el('file').onchange=e=>inspect(e.target.files[0])
el('cancel').onclick=()=>clear(t('Check cancelled','已取消检查'))
el('reset').onclick=()=>clear()
el('example').onclick=()=>inspect(new Blob([Uint8Array.from(atob(sample),c=>c.charCodeAt(0))]))
el('broken').onclick=()=>inspect(new Blob([Uint8Array.from(atob(sample),c=>c.charCodeAt(0)).slice(0,-14)]))
el('save').onclick=()=>{
  if(!result)return
  const a=document.createElement('a')
  a.href=URL.createObjectURL(new Blob([JSON.stringify(result,null,2)],{type:'application/json'}))
  a.download='DiskOtter-report.json'
  a.click()
  setTimeout(()=>URL.revokeObjectURL(a.href),2000)
}
for(const event of ['dragover','drop'])window.addEventListener(event,e=>e.preventDefault())
el('area').ondrop=e=>inspect(e.dataTransfer.files[0])
window.addEventListener('pagehide',()=>clear())

el('preview').onclick=()=>{
  if(!selected)return
  const v=el('video')
  el('player').hidden=false
  v.onerror=()=>{el('media-state').textContent=t('The browser could not decode this preview. Try a desktop player.','浏览器无法解码预览，请用桌面播放器复核。')}
  if(!mediaURL){
    mediaURL=URL.createObjectURL(new Blob([selected],{type:'video/mp4'}))
    v.src=mediaURL
  }
  el('media-state').textContent=t('Check several positions. A preview cannot verify the whole file.','请检查多个时间点，试播无法证明整段内容完好。')
  v.play().catch(()=>{})
}
document.querySelectorAll('[data-position]').forEach(button=>button.onclick=()=>{
  const v=el('video')
  if(Number.isFinite(v.duration))v.currentTime=v.duration*Number(button.dataset.position)
})
el('remux').onclick=()=>{
  if(!copyEnabled||result?.checks.structure!=='structure_readable'||!selected||remuxJob||selected.size>33554432)return
  const src=selected
  const url=URL.createObjectURL(new Blob([workerSource],{type:'text/javascript'}))
  const fail=()=>{el('media-state').textContent=t('Cannot safely move this index. The original copy is unchanged.','该文件不满足索引前移条件，原文件保持不变。')}
  let worker
  try{worker=new Worker(url)}catch{URL.revokeObjectURL(url);fail();return}
  el('remux').disabled=true
  const stop=()=>{
    clearTimeout(timeout)
    worker.terminate()
    URL.revokeObjectURL(url)
    remuxJob=null
    el('remux').disabled=false
  }
  const timeout=setTimeout(()=>{stop();fail()},15000)
  remuxJob={stop}
  worker.onmessage=({data})=>{
    stop()
    if(selected!==src)return
    if(!data.copy){fail();return}
    const link=document.createElement('a')
    link.href=URL.createObjectURL(new Blob([data.copy],{type:'video/mp4'}))
    link.download='DiskOtter-fast-start.mp4'
    link.click()
    setTimeout(()=>URL.revokeObjectURL(link.href),10000)
    el('media-state').textContent=t('Sample bytes checked. Your browser handles saving the copy.','样本字节核对通过，请在浏览器中确认副本已保存。')
  }
  worker.onerror=()=>{stop();fail()}
  src.arrayBuffer().then(buffer=>{
    if(remuxJob?.stop===stop)worker.postMessage({action:'remux',src:buffer},[buffer])
  }).catch(()=>{if(remuxJob?.stop===stop){stop();fail()}})
}
