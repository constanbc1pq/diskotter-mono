'use strict'
const invoke=window.__TAURI__.core.invoke
const el=id=>document.getElementById(id)
const modes={
 folder:['Scan a folder','Open an NTFS image, then choose the folder where the files were deleted. DiskOtter reads volume metadata first and checks file content only inside your selection.'],
 video:['Check a video copy','Choose an MP4 or MOV file. Check the index, dimensions and track positions without decoding the recording.'],
 card:['Survey a card image','Choose a sector-aligned IMG, DD or RAW file. DiskOtter reads each block and checks for a filesystem signature.'],
 deleted:['Find deleted files','Select a complete NTFS image to look for released records and recycle bin pairs. Files with unconfirmed folders appear under Orphans.'],
 formatted:['Find a previous volume','Search the first 512 MiB of the NTFS partition for surviving original file tables. Earlier layouts stay separate from the current folders.']
}
let mode='video',current=null,busy=false,localEnabled=false,liveFolder=false
function controls(locked){
 busy=locked
 el('choose').disabled=locked
 el('choose-local').disabled=locked
 el('rescope').disabled=locked
 for(const key of ['folder-query','scope-folder','recursive'])el(key).disabled=locked
 el('scan-scope').disabled=locked||el('scope-folder').value===''
 el('cancel').hidden=!current||!locked
 document.querySelectorAll('[data-mode]').forEach(b=>b.disabled=locked)
}
function select(key){
 discard()
 mode=key
 el('choose-local').hidden=mode!=='folder'||!localEnabled
 document.querySelectorAll('[data-mode]').forEach(b=>b.setAttribute('aria-pressed',String(b.dataset.mode===key)))
 el('heading').textContent=modes[key][0]
 el('help').textContent=modes[key][1]
 if(key==='folder'&&localEnabled)el('help').textContent='Choose a folder on the authorized non-system NTFS test disk or open an image. Only verified matches can be previewed.'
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
async function run(local=false){
 if(busy)return
 discard()
 controls(true)
 let timer,ticket
 el('report').textContent=''
 el('status').textContent='Choose an input'
 try{
   ticket=local?await invoke('choose_local_folder'):await invoke('choose',{mode})
   liveFolder=local
   if(!ticket){el('status').textContent='Ready';return}
   current=ticket
   controls(true)
   el('status').textContent=mode==='video'?'Checking index…':'Reading image…'
   el('progress').hidden=false
   el('progress').removeAttribute('value')
   if(mode==='folder'){
     el('status').textContent='Reading folder names…'
     const names=await invoke('list_folders',{id:ticket.id})
     if(current!==ticket)return
     if(!names.length){el('status').textContent='No verified folders found. Try Deleted files to look for orphans.';return}
     dirs=names
     showScope()
     return
   }
   if(mode==='card')timer=setInterval(async()=>{
     const n=await invoke('progress',{id:ticket.id}).catch(()=>null)
     if(n!==null&&current===ticket)el('progress').value=100*Number(n)/Number(ticket.length)
   },250)
   const out=await invoke('start',{id:ticket.id})
   if(current===ticket){render(out);return out}
 }catch(e){
   if(!ticket||current===ticket)el('status').textContent=e==='volume_unavailable'||e==='directory_changed'?'Cannot verify the selected test volume, permissions or folder identity. Open an image instead.':e==='ntfs_unavailable'?'A supported NTFS table could not be read. The image may be incomplete or outside current limits.':e==='raw_image_required'?'Select a sector-aligned IMG, DD or RAW image.':'Unable to read this input. Reopen a stable copy.'
 }finally{
   clearInterval(timer)
   if(ticket&&!search&&!dirs.length)await invoke('close_job',{id:ticket.id}).catch(()=>{})
   if(!search&&!dirs.length)current=null
   el('progress').hidden=true
   controls(false)
 }
}
el('choose').onclick=()=>run()
el('choose-local').onclick=()=>run(true)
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
 localEnabled=await invoke('local_folder_enabled')
 controls(false)
 if(smoke){
   for(const key of Object.keys(modes)){
     select(key)
     const result=await run()
     if(key==='folder'){
       if(!el('recursive').checked||!dirs.includes('Photos'))return
       el('scope-folder').value=String(dirs.indexOf('Photos'))
       await scanScope()
       if(files().length!==4)return
       await preview(0)
       if(!el('preview').textContent.includes('local preview'))return
       picked.add(0)
       const oldId=current.id
       await changeScope()
       if(picked.size||!el('preview').hidden||current.id===oldId)return
       el('recursive').checked=false
       await scanScope()
       if(files().length!==2||files().some(f=>!f.path.startsWith('Photos/')))return
     }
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
let search=null,visible=[],picked=new Set(),previewGeneration=0,dirs=[]
function discard(){
 const old=current
 current=null
 if(old)invoke('close_job',{id:old.id}).catch(()=>{})
 dirs=[]
 liveFolder=false
 el('recursive').checked=true
 el('rescope').hidden=el('scope-panel').hidden=true
 el('scope-folder').replaceChildren()
 el('scope-hint').textContent=''
 el('folder-query').value=''
 el('choose').classList.remove('secondary')
 if(mode==='folder')el('choose').textContent='Open disk image'
 clearResults()
}
function clearResults(){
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
 out.layouts.forEach((v,i)=>el('layout').add(new Option((mode==='formatted'?'Earlier layout '+(i+1):mode==='folder'?'Selected folder':'Deleted records')+' · '+v.cluster_bytes+' B clusters · MFT @ '+v.table_offset,String(i))))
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
 const where=mode==='folder'?scopeDescription()+'\n':''
 el('report').textContent=where+layout.withheld+' records withheld due to conflicts, gaps or unsupported mappings.'
 if(!layout.candidates.length&&mode==='folder')el('resultMsg').textContent='No verified matches in this scope. Change the folder or use Deleted files for an independent search including orphans.'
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
function scopeDescription(){
 const v=el('scope-folder').value
 if(!v)return 'Choose a folder to start.'
 return '/'+dirs[Number(v)]+' · '+(el('recursive').checked?'Including subfolders':'This folder only')
}
function describeScope(){
 el('scope-hint').textContent=scopeDescription()
 el('scan-scope').disabled=busy||!el('scope-folder').value
}
function filterDirs(keep=''){
 const q=el('folder-query').value.toLowerCase().trim()
 const visible=document.createDocumentFragment()
 let count=0
 dirs.forEach((name,i)=>{
   if(!name.toLowerCase().includes(q))return
   visible.append(new Option('/'+name,String(i)))
   count++
 })
 el('scope-folder').replaceChildren(visible)
 el('scope-folder').value=keep
 describeScope()
 if(!count)el('scope-hint').textContent='No matching directories. Try another name.'
}
function showScope(keep=''){
 el('scope-panel').hidden=false
 el('rescope').hidden=true
 el('folder-query').value=''
 el('choose').classList.add('secondary')
 el('rescope').textContent=liveFolder?'Change depth':'Change folder or depth'
 el('choose').textContent='Open another image'
 el('status').textContent=liveFolder?'Confirm the selected folder':'Choose a folder'
 el('scope-label').textContent=liveFolder?'Selected Windows folder':'Folder in this image'
 el('folder-query').hidden=liveFolder
 if(liveFolder){
   el('choose').textContent='Open disk image'
   keep='0'
 }
 el('report').textContent=''
 filterDirs(keep)
 el(liveFolder?'recursive':'folder-query').focus()
}
async function changeScope(){
 if(busy||!current)return
 const keep=el('scope-folder').value
 controls(true)
 const previous=current
 clearResults()
 try{
   const next=await invoke('change_folder',{id:previous.id})
   if(previous!==current){await invoke('close_job',{id:next.id}).catch(()=>{});return}
   current=next
   showScope(keep)
 }catch{
   discard()
   el('status').textContent='Please reopen this image.'
 }finally{controls(false)}
}
async function scanScope(){
 if(!current||busy||!el('scope-folder').value)return
 const ticket=current
 const scope={index:Number(el('scope-folder').value),recursive:el('recursive').checked}
 controls(true)
 el('scope-panel').hidden=true
 el('status').textContent='Checking deleted records…'
 el('report').textContent=scopeDescription()
 el('progress').hidden=false
 try{
   const out=await invoke('start',{id:ticket.id,scope})
   if(ticket!==current)return
   render(out)
   el('rescope').hidden=false
 }catch{
   if(ticket!==current)return
   discard()
   el('status').textContent='Cannot verify this folder. Reopen the image and choose again.'
 }finally{el('progress').hidden=true;controls(false)}
}
el('folder-query').oninput=()=>filterDirs()
el('scope-folder').onchange=el('recursive').onchange=describeScope
el('scan-scope').onclick=scanScope
el('rescope').onclick=changeScope
boot().catch(()=>{el('status').textContent='Workspace unavailable'})
