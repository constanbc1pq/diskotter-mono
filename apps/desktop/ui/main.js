'use strict'
const invoke=window.__TAURI__.core.invoke
const el=id=>document.getElementById(id)
const modes={
 video:['Check a video copy','Choose an MP4 or MOV file. Check the index, dimensions and track positions without decoding the recording.'],
 card:['Survey a card image','Choose a sector-aligned IMG, DD or RAW file. DiskOtter reads each block and checks for a filesystem signature.'],
 deleted:['Find deleted files','Select a complete NTFS image to look for released records and recycle bin pairs. Files with unconfirmed folders appear under Orphans.'],
 formatted:['Find a previous volume','Search the first 512 MiB of the NTFS partition for surviving original file tables. Earlier layouts stay separate from the current folders.']
}
let mode='video',current=null,busy=false
function controls(locked){
 busy=locked
 el('choose').disabled=locked
 el('cancel').hidden=!current||!locked
 document.querySelectorAll('[data-mode]').forEach(b=>b.disabled=locked)
}
function select(key){
 discard()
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
 if(out.kind==='search'){renderSearch(out);return}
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
 discard()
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
   if(mode==='card')timer=setInterval(async()=>{
     const n=await invoke('progress',{id:ticket.id}).catch(()=>null)
     if(n!==null&&current===ticket)el('progress').value=100*Number(n)/Number(ticket.length)
   },250)
   const out=await invoke('start',{id:ticket.id})
   if(current===ticket){render(out);return out}
 }catch(e){
   if(!ticket||current===ticket)el('status').textContent=e==='ntfs_unavailable'?'A supported NTFS table could not be read. The image may be incomplete or outside current limits.':e==='raw_image_required'?'Select a sector-aligned IMG, DD or RAW image.':'Unable to read this input. Reopen a stable copy.'
 }finally{
   clearInterval(timer)
   if(ticket&&!search)await invoke('close_job',{id:ticket.id}).catch(()=>{})
   if(!search)current=null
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
 discard()
 el('status').textContent='Cancelled · previously saved copies remain on the destination.'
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
     if(key==='video'&&result?.report?.findings[0].code!=='no_index')return
     if(key==='card'&&(result?.signature!=='NTFS'||result?.covered!=='65536'))return
     if(key==='deleted'||key==='formatted'){
       if(result?.layouts[0]?.candidates[0]?.name!=='sample.txt')return
       await preview(0)
       if(!el('preview').textContent.includes('local preview'))return
     }
     if(document.body.textContent.includes('PRIVATE_MARKER'))return
   }
   await invoke('smoke_done')
 }
}
let search=null,visible=[],picked=new Set(),previewGeneration=0
function discard(){
 const old=current
 current=null
 if(old)invoke('close_job',{id:old.id}).catch(()=>{})
 search=null
 previewGeneration++
 el('files').hidden=true
 el('preview').hidden=true
 el('preview').textContent=''
 el('resultMsg').textContent=''
 for(const id of ['rows','folder','layout'])el(id).replaceChildren()
 el('filter').value=''
 picked.clear()
}
const folderOf=f=>!f.path?'?':f.path.includes('/')?'/'+f.path.slice(0,f.path.lastIndexOf('/')):'/'
const layoutIndex=()=>Number(el('layout').value)
const files=()=>search.layouts[layoutIndex()].candidates
function renderSearch(out){
 if(!out.layouts.length){
   el('status').textContent='No earlier file table found in the search window'
   return
 }
 search=out
 el('files').hidden=false
 out.layouts.forEach((v,i)=>el('layout').add(new Option((mode==='formatted'?'Earlier layout '+(i+1):'Deleted records')+' · '+v.cluster_bytes+' B clusters · MFT @ '+v.table_offset,String(i))))
 changeLayout()
}
function changeLayout(){
 previewGeneration++
 picked.clear()
 el('filter').value=''
 el('preview').hidden=true
 el('resultMsg').textContent=search.export_enabled?'Save to a separate physical disk. Choose up to 1,000 at a time.':'This build supports preview. Separate-disk export requires Windows.'
 const layout=search.layouts[layoutIndex()]
 el('status').textContent=layout.candidates.length+' candidates'
 el('report').textContent=layout.withheld+' records withheld due to conflicts, gaps or unsupported mappings.'
 const folders=new Set(files().map(folderOf))
 el('folder').replaceChildren(new Option('All folders',''))
 for(const folder of [...folders].sort())el('folder').add(new Option(folder==='?'?'Orphans':folder,folder))
 refresh()
}
function totals(){
 el('count').textContent=picked.size+' selected · '+visible.length+' shown'
 el('all').checked=visible.length>0&&visible.every(i=>picked.has(i))
 el('save').disabled=busy||!search?.export_enabled||!picked.size||picked.size>1000
}
function refresh(){
 if(!search)return
 const q=el('filter').value.trim().toLowerCase(),folder=el('folder').value
 const rows=document.createDocumentFragment()
 visible=[]
 files().forEach((file,i)=>{
   if(folder&&folderOf(file)!==folder)return
   if(!(file.path||file.name).toLowerCase().includes(q))return
   visible.push(i)
   const row=document.createElement('div'),check=document.createElement('input'),btn=document.createElement('button'),size=document.createElement('span')
   row.className='row'
   check.type='checkbox'
   check.setAttribute('aria-label','Select '+file.name)
   check.checked=picked.has(i)
   check.onchange=()=>{if(check.checked)picked.add(i);else picked.delete(i);totals()}
   btn.textContent=file.path||('Orphan · '+file.name)
   btn.onclick=()=>preview(i)
   size.textContent=Number(file.length).toLocaleString()+' B'
   row.append(check,btn,size)
   rows.append(row)
 })
 el('rows').replaceChildren(rows)
 totals()
}
async function preview(item){
 if(!current||busy)return
 const g=++previewGeneration
 const f=files()[item]
 const data=await invoke('preview',{id:current.id,layout:layoutIndex(),item}).catch(()=>null)
 if(g!==previewGeneration)return
 el('preview').hidden=false
 if(!data){el('preview').textContent='Preview unavailable';return}
 const text=new TextDecoder().decode(Uint8Array.from(data)).replace(/[\x00-\x08\x0b-\x1f\x7f]/g,'·')
 const hex=data.slice(0,32).map(b=>b.toString(16).padStart(2,'0')).join(' ')
 el('preview').textContent=f.origin.replaceAll('_',' ')+' · record '+f.record_id+'\nSHA-256 '+f.sha256+'\n\nFirst '+data.length+' bytes\n'+text+'\n\nHex header\n'+hex
}
el('folder').onchange=refresh
el('filter').oninput=refresh
el('layout').onchange=changeLayout
el('all').onchange=()=>{
 for(const i of visible)if(el('all').checked)picked.add(i);else picked.delete(i)
 refresh()
}
el('save').onclick=async()=>{
 if(!search||busy||!current)return
 const id=current.id
 controls(true)
 el('layout').disabled=el('save').disabled=true
 el('resultMsg').textContent='Choose another physical disk. Each copy will be read back and checked.'
 try{
   const count=await invoke('save_candidates',{id,layout:layoutIndex(),items:[...picked]})
   if(current?.id===id)el('resultMsg').textContent=count?count+' copies saved and read back.':'Save cancelled.'
 }catch(e){
   const errors={same_disk:'Select a different physical drive.',unknown_disk:'Cannot verify the physical drive. Choose a direct local disk.',no_space:'Insufficient free space.',verify_failed:'Verification failed. The incomplete copy was discarded.'}
   if(current?.id===id)el('resultMsg').textContent=errors[e]||'Save stopped. Completed files are still on the destination.'
 }finally{
   controls(false)
   el('layout').disabled=false
   if(search)totals()
 }
}
boot().catch(()=>{el('status').textContent='Workspace unavailable'})
