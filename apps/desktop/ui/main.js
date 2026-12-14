'use strict'
const invoke=window.__TAURI__.core.invoke
const el=id=>document.getElementById(id)
const modes={
 video:['Check a video copy','Choose an MP4 or MOV file. Check the index, dimensions and track positions without decoding the recording.'],
 card:['Survey a card image','Choose a sector-aligned IMG, DD or RAW file. DiskOtter reads each block and checks for a filesystem signature.'],
 deleted:['Deleted files · image check','Keep the volume unchanged. This build checks the readability of an existing image only. Deleted records are not listed yet.'],
 formatted:['Quick format · image check','Keep the old and current layouts separate. This build checks the existing image only. It cannot reconstruct an earlier layout yet.']
}
let mode='video',current=null,busy=false
function controls(locked){
 busy=locked
 el('choose').disabled=locked
 el('cancel').hidden=!current
 document.querySelectorAll('[data-mode]').forEach(b=>b.disabled=locked)
}
function select(key){
 mode=key
 document.querySelectorAll('[data-mode]').forEach(b=>b.setAttribute('aria-pressed',String(b.dataset.mode===key)))
 el('heading').textContent=modes[key][0]
 el('help').textContent=modes[key][1]
 el('choose').textContent=key==='video'?'Choose video copy':'Open disk image'
 el('report').textContent=''
 el('status').textContent='Ready'
}
document.querySelectorAll('[data-mode]').forEach(b=>b.onclick=()=>select(b.dataset.mode))
function render(out){
 if(out.kind==='survey'){
   el('status').textContent='Image read complete'
   el('report').textContent='Header signature · '+out.signature+'\nBytes checked · '+out.covered+'\nUnread blocks · '+out.unknown_blocks+'\nFiles have not been searched or recovered.'
 }else{
   const r=out.report
   el('status').textContent=({structure_readable:'Index readable',suspicious:'Possible structural issue',unchecked:'Check inconclusive',unsupported:'Outside supported formats'})[r.checks.structure]
   el('report').textContent=[r.findings[0].reason,'Read '+r.coverage.bytes_read+' of '+r.coverage.length+' bytes',...r.tracks.map(t=>[t.codec,t.dimensions?.join(' × '),Number(t.duration_ms)/1000+' s'].filter(Boolean).join(' · ')),'Playback and origin remain unchecked.'].join('\n')
 }
}
async function run(){
 if(busy)return
 controls(true)
 let timer,ticket
 el('report').textContent=''
 el('status').textContent='Choose an input'
 try{
   ticket=await invoke('choose',{mode})
   if(!ticket){el('status').textContent='Ready';return}
   current=ticket
   controls(true)
   el('status').textContent=mode==='video'?'Checking index…':'Reading image…'
   el('progress').hidden=false
   el('progress').removeAttribute('value')
   if(mode!=='video')timer=setInterval(async()=>{
     const n=await invoke('progress',{id:ticket.id}).catch(()=>null)
     if(n!==null&&current===ticket)el('progress').value=100*Number(n)/Number(ticket.length)
   },250)
   const out=await invoke('start',{id:ticket.id})
   if(current===ticket){render(out);return out}
 }catch(e){
   if(!ticket||current===ticket)el('status').textContent=e==='raw_image_required'?'Select a sector-aligned IMG, DD or RAW image.':'Unable to read this input. Reopen a stable copy.'
 }finally{
   clearInterval(timer)
   if(ticket)await invoke('close_job',{id:ticket.id}).catch(()=>{})
   current=null
   el('progress').hidden=true
   controls(false)
 }
}
el('choose').onclick=run
el('cancel').onclick=()=>{
 if(!current)return
 const id=current.id
 current=null
 el('cancel').hidden=true
 el('status').textContent='Cancelled'
 invoke('close_job',{id}).catch(()=>{})
}
async function boot(){
 select('video')
 const smoke=await invoke('workspace_ready')
 controls(false)
 if(smoke){
   for(const key of Object.keys(modes)){
     select(key)
     const result=await run()
     if(key==='video'?result?.report?.findings[0].code!=='no_index':result?.signature!=='NTFS'||result?.covered!=='65536')return
     if(document.body.textContent.includes('PRIVATE_MARKER'))return
   }
   await invoke('smoke_done')
 }
}
boot().catch(()=>{el('status').textContent='Workspace unavailable'})
