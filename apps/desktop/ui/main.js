'use strict'
const invoke=window.__TAURI__.core.invoke
const el=id=>document.getElementById(id)
const modes={
 fragments:['Reassemble video fragments','Experimental · Search the first 128 MiB of an image for AVC video with a surviving index. Gaps split recoverable video into separate silent H.264 excerpts starting at keyframes. A candidate can still contain damaged frames or unrelated audio.'],
 folder:['Scan a folder','Open an NTFS image, then choose the folder where the files were deleted. DiskOtter reads volume metadata first and checks file content only inside your selection.'],
 video:['Check a video copy','Choose an MP4 or MOV file. Check the index, dimensions and track positions with optional local decode verification.'],
 card:['Open a card image','Choose a sector-aligned IMG, DD or RAW file. Find live and deleted FAT32 or exFAT files. Other images get a read-through check.'],
 deleted:['Find deleted files','Select a complete NTFS image to look for released records and recycle bin pairs. Files with unconfirmed folders appear under Orphans.'],
 formatted:['Find a previous volume','Search the first 512 MiB of the NTFS partition for surviving file tables and contiguous JPEG or MP4 data in free space. Earlier layouts stay separate from the current folders.']
}
let mode='video',current=null,busy=false,localEnabled=false,liveFolder=false
function controls(locked){
 busy=locked
 macControls(locked)
 for(const node of document.querySelectorAll('#layout,#back,#next,#open-task,#open-image,[data-action],#validation button'))node.disabled=locked
 el('save').disabled=locked||!search?.export_enabled||!picked.size||picked.size>1000

 el('disk').disabled=el('refresh-disks').disabled=locked
 el('scan-disk').disabled=locked||!el('disk').value
 el('resume').disabled=locked
 for(const node of document.querySelectorAll('#rows input,#rows button,#clear-picks,#all,#origin,#category,#filter,#directory-search'))node.disabled=locked
 el('choose').disabled=locked
 el('choose-local').disabled=locked
 el('rescope').disabled=locked
 for(const key of ['folder-query','scope-folder','recursive','dirs-back','dirs-next'])el(key).disabled=locked
 el('dirs-back').disabled=locked||dirPage===0
 el('dirs-next').disabled=locked||(dirPage+1)*dirSize>=matchingDirs.length
 el('scan-scope').disabled=locked||el('scope-folder').value===''
 el('expand-packages').disabled=locked
 el('cancel').hidden=!current||!locked
 document.querySelectorAll('[data-mode]').forEach(b=>b.disabled=locked)
}
function select(key){
 el('instructions').hidden=true
 el('open-image').hidden=true

 discard()
 mode=key
 macSelect(key)
 el('drives').hidden=!localEnabled||!['deleted','formatted','card'].includes(key)
 el('disk').replaceChildren(new Option('Refresh to find eligible drives',''))
 el('scan-disk').disabled=true
 el('scan-disk').textContent=key==='card'?'Create or resume image':'Scan selected disk'
 el('disk-label').textContent=key==='card'?'USB or SD drive · full image':'Physical disk or partition'
 el('disk-note').textContent=key==='card'?'Imaging reads the entire device. Choose another disk with enough free space. To resume, select the same destination folder. Only verified images receive the IMG extension.':'Only healthy non-system drives are available. Pause writes to the source. Confirm the disk number in Windows.'
 el('choose-local').hidden=mode!=='folder'||!localEnabled
 document.querySelectorAll('[data-mode]').forEach(b=>b.setAttribute('aria-pressed',String(b.dataset.mode===key)))
 el('heading').textContent=modes[key][0]
 el('help').textContent=modes[key][1]
 if(key==='folder'&&localEnabled)el('help').textContent='Choose a folder on a non-system NTFS drive or open an image. Only verified matches can be previewed.'
 if(key==='deleted'&&localEnabled)el('help').textContent='Scan a physical drive, one NTFS partition or an image for deleted files. Choose Scan a folder to limit the search to a directory.'
 el('choose').textContent=key==='video'?'Choose video copy':'Open disk image'
 if(macModes[key])el('choose').textContent=macModes[key][2]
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
   el('report').textContent=[r.findings[0].reason,'Read '+r.coverage.bytes_read+' of '+r.coverage.length+' bytes',...r.tracks.map(t=>[t.codec,t.dimensions?.join(' × '),Number(t.duration_ms)/1000+' s'].filter(Boolean).join(' · ')),out.decode?.status==='decoded'?'Decoded '+out.decode.frames+' frames · origin unverified':out.decode?.status==='not_verified'?'Decode failed or incomplete · keep the source':'Playback and origin remain unchecked.'].join('\n')
 }
}
const accessErrors={
 device_disabled:'This device model or bus is disabled. Use an existing verified image.',
 cannot_create:'Cannot create a file on this target. Choose a writable folder on another physical disk.',
 write_failed:'Write failed. Check the free space and reconnect the target. Completed copies will be rechecked.',
 invalid_batch:'This task does not match the scan, layout, depth or selection. Choose the original batch folder.',
 invalid_authorization:'Receipt mismatch. Keep the original task and contact support for review.',
 refunded:'Refund confirmed. This receipt cannot authorize another export.',
 order_review:'Order needs review. Use Sync before starting any other checkout.',
 not_delivered:'Finish an authorized export before sharing confirmation.',
 unpaid:'No local receipt yet. Sync the original order.',
 use_retry:'This task already has a receipt. Use Export with saved receipt.',
 checkout_disabled:'Checkout is unavailable. Previous receipts can be retried offline.',
 offline:'Cannot reach the merchant. Retry with a saved receipt or sync later.',
 ineligible:'Insufficient evidence, storage or approval for this batch. No order was created.',
 source_changed:'Source identity, contents or allocation changed. Scan again.',

 already_exists:'An image already exists. Choose another folder to start a new copy.',
 checkpoint_mismatch:'Source bytes differ from the saved prefix. The partial image was left untouched.',
 same_disk:'Choose a destination on another physical disk.',
 unknown_disk:'Cannot verify a direct physical disk for the destination.',
 no_space:'Not enough free space. Choose a different destination.',
 image_interrupted:'Read failed. Imaging paused at the first unreadable block. Assess the drive before retrying.',
 verify_failed:'Read-back verification failed. The partial image has not been promoted.',
 permission_cancelled:'Access cancelled. No disk was opened.',
 volume_unavailable:'Choose a healthy, unlocked, non-system disk. Check permissions or open an image.',
 reparse_point:'Choose a direct local folder without junctions or symbolic links.',
 select_subfolder:'Select a folder below the drive root, or scan the entire partition in Deleted files.',
 device_changed:'The source changed or disconnected. Refresh disks and verify the drive.',
 directory_changed:'This folder no longer matches its NTFS record. Choose it again.'
}
el('disk').onchange=()=>{el('scan-disk').disabled=busy||!el('disk').value}
el('refresh-disks').onclick=async()=>{
 if(busy)return
 discard()
 controls(true)
 el('report').textContent=''
 el('status').textContent='Looking for eligible disks…'
 el('disk').replaceChildren(new Option('Choose a physical disk or partition',''))
 try{
   const list=await invoke('physical_disks',{imaging:mode==='card'})
   for(const row of list)el('disk').add(new Option(row.label,row.id))
   el('status').textContent=list.length?'Choose a source':'No eligible drive found. You can still open an image.'
 }catch(e){el('status').textContent=accessErrors[e]||'Disk discovery failed. Open an image instead.'}
 finally{controls(false)}
}
el('scan-disk').onclick=()=>{if(el('disk').value)run(false,el('disk').value)}
async function run(local=false,diskId=null){
 if(busy)return
 discard()
 controls(true)
 let timer,ticket
 el('report').textContent=''
 el('status').textContent='Choose an input'
 try{
   if(diskId){
     el('status').textContent='Confirm read-only access in Windows…'
     el('disk').replaceChildren(new Option('Refresh to find eligible drives',''))
   }
   ticket=diskId?await invoke('choose_disk',{id:diskId,mode:mode==='card'?'imaging':mode}):local?await invoke('choose_local_folder'):await invoke('choose',{mode})
   liveFolder=local
   if(!ticket){el('status').textContent='Ready';return}
   current=ticket
   el('source').textContent=ticket.source_label+' · '+Number(ticket.length).toLocaleString()+' bytes'
   el('source').hidden=false
   controls(true)
   el('status').textContent=mode==='video'?'Checking index…':diskId?'Reading disk metadata…':'Reading image…'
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
   timer=setInterval(async()=>{
     const n=await invoke('progress',{id:ticket.id}).catch(()=>null)
     if(n!==null&&current===ticket){
       if(mode==='card'){
         el('progress').value=100*Number(n)/Number(ticket.length)
         if(diskId&&Number(n)>0)el('status').textContent=n===ticket.length?'Reading back the image…':'Imaging · '+(Number(n)/1048576).toFixed(1)+' MiB read'
       }
       else el('status').textContent='Scanning · '+(Number(n)/1048576).toFixed(1)+' MiB read'
     }
   },250)
   if(diskId&&mode==='card'){
     el('status').textContent='Choose another disk · '+(Number(ticket.length)/1073741824).toFixed(2)+' GiB required'
     const receipt=await invoke('image_disk',{id:ticket.id})
     if(current===ticket){
       el('status').textContent=receipt?'Image verified':'Imaging cancelled'
       el('report').textContent=receipt||''
       el('open-image').hidden=!receipt
       el('open-image').onclick=()=>{el('open-image').hidden=true;run()}

     }
     return
   }
   const out=await invoke('start',{id:ticket.id})
   if(current===ticket){render(out);return out}
 }catch(e){
   if(e==='image_interrupted'&&current===ticket){
     const checked=await invoke('progress',{id:ticket.id}).catch(()=>null)
     if(current===ticket&&checked!==null)el('report').textContent='Unconfirmed range · bytes '+checked+' to '+ticket.length+' (exclusive). Read details are in the destination map.'
   }
   if(!ticket||current===ticket)el('status').textContent=accessErrors[e]||(e==='ntfs_unavailable'?'A supported NTFS table could not be read. The image may be incomplete or outside current limits.':e==='raw_image_required'?'Select a sector-aligned IMG, DD or RAW image.':'Unable to read this input. Reopen a stable copy.')
 }finally{
   clearInterval(timer)
   if(ticket&&!search&&!dirs.length)await invoke('close_job',{id:ticket.id}).catch(()=>{})
   if(!search&&!dirs.length)current=null
   el('progress').hidden=true
   controls(false)
 }
}
el('choose').onclick=()=>macModes[mode]?macOpen(mode):run()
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
let prefs={},lastSelection=''
async function boot(){
 prefs=await invoke('preferences')
 el('version').textContent='DiskOtter '+prefs.version+(prefs.preview?' · Free preview':' · Licensed export')
 el('support').textContent=[prefs.support,prefs.feedback].filter(v=>v?.startsWith('https://')).join(' · ')||'Support links are not configured in this build.'
 el('save').hidden=!prefs.preview
 el('license').hidden=!prefs.can_retry
 document.querySelector('[data-action="begin"]').hidden=!prefs.can_buy
 if(prefs.pilot)document.querySelector('[data-action="begin"]').textContent='Request pilot checkout'

 const smoke=await invoke('workspace_ready')
 localEnabled=await invoke('local_folder_enabled')
 initMac()
 select(prefs.mac?'apple':localEnabled?'deleted':'video')
 controls(false)
 if(smoke){
   for(const key of Object.keys(modes).filter(k=>!macModes[k])){
     select(key)
     const result=await run()
     if(key==='folder'){
       if(!el('recursive').checked||!dirs.includes('Photos'))return
       el('scope-folder').value=String(dirs.indexOf('Photos'))
       await scanScope()
       if(files().length!==4)return
       await preview(0)
       if(!el('preview').textContent.includes('local preview')||el('trace').hidden||!el('trace').querySelector('details'))return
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
   if(prefs.mac&&!(await macSmoke()))return
   mode='deleted'
   clearResults()
   const candidates=Array.from({length:10000},(_,i)=>({path:'Item'+i+'/a.txt',name:'a.txt',length:'1',origin:'deleted'}))
   candidates.push({name:'lost.txt',length:'1',origin:'deleted'})
   renderSearch({layouts:[{candidates,volume_offset:'0',cluster_bytes:4096,table_offset:'0',withheld:0}]})
   el('browse').open=true
   directoryBox.scrollTop=9990*dirHeight
   paintFolders()
   if(directoryBox.scrollTop<9000*dirHeight||directoryBox.querySelectorAll('[role=option]').length>16)return
   el('directory-search').value='Item9999'
   filterFolders()
   chooseFolder(1)
   if(visible.length!==1||visible[0]!==9999)return
   el('directory-search').value='No verified'
   filterFolders()
   chooseFolder(1)
   if(visible.length!==1||visible[0]!==10000)return
   await invoke('smoke_done')
 }
}
let search=null,visible=[],picked=new Set(),previewGeneration=0,dirs=[]
function discard(){
 macDiscard()
 const old=current
 current=null
 if(old)invoke('close_job',{id:old.id}).catch(()=>{})
 dirs=[]
 matchingDirs=[]
 el('source').hidden=true
 el('source').textContent=''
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
let objectURL
function clearMedia(){
 el('joins').replaceChildren()
 el('trace').hidden=true
 el('trace').replaceChildren()
 if(objectURL)URL.revokeObjectURL(objectURL)
 objectURL=null
 el('visual').hidden=true
 el('media').replaceChildren()
 el('visual-msg').textContent=''
}
for(const btn of document.querySelectorAll('[data-at]'))btn.onclick=()=>{
 const v=el('media').querySelector('video')
 if(v&&Number.isFinite(v.duration))v.currentTime=Number(btn.dataset.at)*v.duration
}
function clearResults(){
 el('validation').hidden=el('checkout').hidden=true
 clearMedia()
 search=null
 previewGeneration++
 el('files').hidden=true
 el('preview').hidden=true
 el('preview').textContent=''
 el('resultMsg').textContent=''
 directories=[];matches=[];folderChoice='';el('browse').open=false
 for(const id of ['rows','folder','layout'])el(id).replaceChildren()
 el('filter').value=el('size-filter').value=''
 picked.clear()
}
const folderOf=f=>!f.path?'?':f.path.includes('/')?'/'+f.path.slice(0,f.path.lastIndexOf('/')):'/'
const layoutIndex=()=>Number(el('layout').value)
const files=()=>search.layouts[layoutIndex()].candidates
function renderSearch(out){
 if(!out.layouts.length){
   el('status').textContent=mode==='fragments'?'No unique reconstruction within this range':'No earlier file table found in the search window'
   return
 }
 search=out
 el('resume').hidden=!out.export_enabled
 el('files').hidden=false
 if(macModes[mode])out.layouts.forEach((v,i)=>el('layout').add(new Option(macLabel+' · '+(i+1)+' · '+v.candidates.length+' files',String(i))))
 else out.layouts.forEach((v,i)=>el('layout').add(new Option((v.candidates[0]?.origin==='silent_avc_excerpt_unverified'?'Partial AVC · no audio or timeline':mode==='fragments'?'AVC · check individual results':mode==='card'?(i===0?'Current card files':'Possible older card layout '+i):v.candidates[0]?.origin==='anonymous_content'?'Anonymous · contiguous content':mode==='formatted'?'Earlier layout '+(i+1):mode==='folder'?'Selected folder':'Deleted records')+' · Partition @ '+v.volume_offset+' · '+v.cluster_bytes+' B clusters'+(mode==='card'||v.table_offset==='0'?'':' · MFT @ '+v.table_offset),String(i))))
 changeLayout()
}
function changeLayout(){
 clearMedia()
 previewGeneration++
 picked.clear()
 el('filter').value=el('size-filter').value=''
 el('preview').hidden=true
 el('resultMsg').textContent=search.export_enabled?'Choose up to 1,000 items. Save to another disk. Retry with the same selection and destination to verify and skip completed files.':'This build supports preview. Separate-disk export requires Windows or macOS.'
 const layout=search.layouts[layoutIndex()]
 el('package-toggle').hidden=!macModes[mode]||!layout.candidates.some(f=>macPackage(f))
 el('expand-packages').checked=false
 el('status').textContent=layout.candidates.length+' candidates'
 const where=mode==='folder'?scopeDescription()+'\n':macModes[mode]?macSummary+'\n'+(search.metadata_read?'Index read · '+Number(search.metadata_read).toLocaleString()+' bytes\n':''):''
 el('report').textContent=where+(search.skipped_partitions?search.skipped_partitions+' partitions unread. ':'')+(layout.limited?'Partial results · scan limit reached. ':'')+layout.withheld+' records withheld due to conflicts, gaps or unsupported mappings.'
 if(layout.excluded?.length){
   const details=document.createElement('details')
   const summary=document.createElement('summary'),list=document.createElement('ol')
   summary.textContent=layout.excluded.length+' blocked mappings · first conflicting range per file'
   for(const span of layout.excluded){
     const row=document.createElement('li')
     row.textContent=(span.reason==='allocated_now'?'In use':'Allocation unknown')+' · '+span.start+' → '+span.end+' (exclusive)'
     list.append(row)
   }
   details.append(summary,list)
   el('report').append(details)
 }
 if(!layout.candidates.length&&mode==='folder')el('resultMsg').textContent='No verified matches in this scope. Change the folder or use Deleted files for an independent search including orphans.'
 el('category').value=''
 el('origin').replaceChildren(new Option('All recovery methods',''))
 for(const key of new Set(files().map(f=>f.origin)))el('origin').add(new Option(key.replaceAll('_',' '),key))
 directories=[...new Set(files().map(folderOf))].sort()
 resetFolders()
 refresh()
}
let directories=[],matches=[],folderChoice='',activeDir=0
const directoryBox=el('folder'),dirHeight=30
const dirLabel=name=>name==='?'?'No verified path':name||'All folders'
function resetFolders(){
 folderChoice=''
 el('browse').open=false
 el('chosen-folder').textContent=dirLabel('')
 el('directory-search').value=''
 filterFolders()
}
function filterFolders(){
 const q=el('directory-search').value.trim().toLowerCase()
 matches=['',...directories.filter(key=>dirLabel(key).toLowerCase().includes(q))]
 activeDir=q&&matches.length>1?1:0
 directoryBox.scrollTop=0
 paintFolders()
}
function chooseFolder(index){
 if(busy||!search||index>=matches.length)return
 folderChoice=matches[index]
 el('chosen-folder').textContent=dirLabel(folderChoice)
 el('browse').open=false
 el('chosen-folder').focus()
 refresh()
}
function paintFolders(){
 if(!matches.length)return
 const start=Math.max(0,Math.floor(directoryBox.scrollTop/dirHeight)-4)
 const end=Math.min(matches.length,start+16)
 const container=document.createElement('div')
 container.style.paddingTop=start*dirHeight+'px'
 container.style.paddingBottom=(matches.length-end)*dirHeight+'px'
 directoryBox.removeAttribute('aria-activedescendant')
 for(let i=start;i<end;i++){
   const key=matches[i],row=document.createElement('div')
   row.textContent=row.title=dirLabel(key)
   row.id='dir-'+i
   row.setAttribute('role','option')
   row.setAttribute('aria-selected',String(key===folderChoice))
   row.setAttribute('aria-posinset',String(i+1))
   row.setAttribute('aria-setsize',String(matches.length))
   if(i===activeDir){
     row.className='active'
     directoryBox.setAttribute('aria-activedescendant',row.id)
   }
   row.onclick=()=>chooseFolder(i)
   container.append(row)
 }
 directoryBox.replaceChildren(container)
}
directoryBox.onscroll=paintFolders
el('directory-search').oninput=filterFolders
el('directory-search').onkeydown=e=>{
 if(e.key==='ArrowDown'){e.preventDefault();directoryBox.focus()}
 if(e.key==='Enter')chooseFolder(activeDir)
}
directoryBox.onkeydown=e=>{
 if(e.key==='Enter'||e.key===' '){e.preventDefault();chooseFolder(activeDir);return}
 const move={ArrowUp:-1,ArrowDown:1,PageDown:6,PageUp:-6,Home:-matches.length,End:matches.length}[e.key]
 if(move===undefined)return
 e.preventDefault()
 activeDir=Math.min(matches.length-1,Math.max(0,activeDir+move))
 const offset=activeDir*dirHeight
 if(offset<directoryBox.scrollTop)directoryBox.scrollTop=offset
 if(offset+dirHeight>directoryBox.scrollTop+directoryBox.clientHeight)directoryBox.scrollTop=offset+dirHeight-directoryBox.clientHeight
 paintFolders()
}
el('clear-picks').onclick=()=>{if(!busy&&search){picked.clear();refresh(true)}}
function totals(){
 const selection=[current?.id,layoutIndex(),...[...picked].sort((a,b)=>a-b)].join('-')
 if(selection!==lastSelection){
   el('validation').hidden=el('checkout').hidden=true
   el('checkout').value=''
   lastSelection=selection
 }
 for(const node of document.querySelectorAll('[data-action]'))node.disabled=busy||!picked.size||picked.size>1000||!search?.export_enabled

 const bytes=[...picked].reduce((n,i)=>n+Number(files()[i].length),0)
 el('count').textContent=picked.size+' selected · '+(bytes/1048576).toFixed(2)+' MiB · '+visible.length+' shown'
 el('clear-picks').disabled=busy||!picked.size
 el('all').indeterminate=visible.some(i=>picked.has(i))&&visible.some(i=>!picked.has(i))
 el('all').checked=visible.length>0&&visible.every(i=>picked.has(i))
 el('save').disabled=busy||!search?.export_enabled||!picked.size||picked.size>1000
}
let page=0
const perPage=100
el('back').onclick=()=>{page--;refresh(true)}
el('next').onclick=()=>{page++;refresh(true)}
function category(file){
 const name=file.name
 if(file.profile?.possible_proxy)return 'proxy'
 if(/\.lrv$|(?:^|[_.-])proxy[_.-]/i.test(name))return 'proxy'
 if(/\.(mp4|mov|m4v|avi|mkv|h264|mts)$/i.test(name))return 'video'
 if(/\.(jpg|jpeg|png|tif|tiff|heic|dng|cr2)$/i.test(name))return 'photo'
 if(/\.(docx?|xlsx?|pptx?|pdf|txt|rtf|csv)$/i.test(name))return 'document'
 return 'other'
}
function macPackage(file){
 return file.path?.match(/^(.+?\.(?:app|bundle|framework|photoslibrary|photolibrary|pages|numbers|key|rtfd|pkg|xcodeproj|band|logicx|imovielibrary))\//i)?.[1]
}
el('expand-packages').onchange=()=>{picked.clear();clearMedia();previewGeneration++;el('preview').hidden=true;refresh()}
function refresh(keep=false){
 if(keep!==true)page=0
 if(!search)return
 const q=el('filter').value.trim().toLowerCase(),folder=folderChoice
 const rows=document.createDocumentFragment()
 visible=[]
 files().forEach((file,i)=>{
   const size=Number(file.length)/1048576
   if(el('size-filter').value&&el('size-filter').value!==(size<1?'s':size<100?'m':'l'))return
   if(folder&&folderOf(file)!==folder)return
   if(el('origin').value&&file.origin!==el('origin').value)return
   if(el('category').value&&category(file)!==el('category').value)return
   if(!(file.path||file.name).toLowerCase().includes(q))return
   visible.push(i)
 })
 const packages=new Map()
 if(!el('package-toggle').hidden&&!el('expand-packages').checked){
    const groups=new Map()
    visible=visible.filter(i=>{
      const name=macPackage(files()[i])
      if(!name)return true
      if(groups.has(name)){groups.get(name).indices.push(i);return false}
      const bundle={name,indices:[i]}
      groups.set(name,bundle)
      packages.set(i,bundle)
      return true
    })
 }
 const total=visible.length
 page=Math.max(0,Math.min(page,Math.ceil(total/perPage)-1))
 el('pager').hidden=total<=perPage
 el('page-info').textContent=(page+1)+' / '+Math.ceil(total/perPage)+' · '+total+' matches'
 el('back').disabled=page===0
 el('next').disabled=(page+1)*perPage>=total
 visible=visible.slice(page*perPage,(page+1)*perPage)
 const representatives=visible
 visible=representatives.flatMap(i=>packages.get(i)?.indices||[i])
 for(const i of representatives){
   const file=files()[i]
   const row=document.createElement('div'),check=document.createElement('input'),btn=document.createElement('button'),size=document.createElement('span')
   row.className='row'
   check.type='checkbox'
   check.setAttribute('aria-label','Select '+file.name)
   check.checked=picked.has(i)
   check.disabled=busy
   check.onchange=()=>{if(check.checked)picked.add(i);else picked.delete(i);totals()}
   btn.textContent=(mode==='card'?(file.origin.includes('deleted')?'[Deleted] ':file.origin==='previous_card_layout_guess'?'[Historical guess] ':'[Live] '):'')+(file.path||((file.origin==='anonymous_content'?'No original name · ':'Orphan · ')+file.name))
   if(mode==='fragments')btn.textContent=(file.samples?'[Silent excerpt] ':'[Reconstructed] ')+file.name
   if(file.origin==='avc_decode_failed')btn.textContent='[Decode failed] '+file.name
   if(file.origin==='avc_decoded_origin_unverified')btn.textContent='[Decoded] '+file.name
   if(category(file)==='proxy')btn.textContent='[Possible proxy] '+btn.textContent
   btn.disabled=busy
   btn.onclick=()=>preview(i)
   size.textContent=Number(file.length).toLocaleString()+' B'
   if(packages.has(i)){
     const {name,indices}=packages.get(i)
     btn.textContent='[Package] '+name+' · '+indices.length+' matching files · Expand'
     btn.onclick=()=>{el('expand-packages').checked=true;el('expand-packages').onchange();el('filter').value=name+'/';refresh()}
     check.checked=indices.every(n=>picked.has(n))
     check.indeterminate=!check.checked&&indices.some(n=>picked.has(n))
     check.setAttribute('aria-label','Select matching files in '+name)
     check.onchange=()=>{for(const n of indices)if(check.checked)picked.add(n);else picked.delete(n);totals()}
     size.textContent=indices.reduce((sum,n)=>sum+Number(files()[n].length),0).toLocaleString()+' B'
   }
   if(file.apple&&!packages.has(i))btn.textContent='['+file.origin.replaceAll('_',' ')+'] '+btn.textContent
   row.append(check,btn,size)
   rows.append(row)
 }
 el('rows').replaceChildren(rows)
 totals()
}
// The sample chart shows decode order only. A discontinuity is never
// converted into a fabricated duration or joined to another excerpt.
function showEvidence(item,evidence,spans){
 const trace=el('trace'),file=files()[item]
 trace.replaceChildren()
 trace.hidden=false
 const line=(tag,text)=>{
   const element=document.createElement(tag)
   element.textContent=text
   trace.append(element)
   return element
 }
 line('b',file.path||file.name)
 if(file.apple){
   const a=file.apple
   const when=t=>t&&Number.isFinite(new Date(Number(t)/1e6).getTime())?new Date(Number(t)/1e6).toLocaleString():'Unknown'
   line('p',a.format+' · '+a.view+' · XID / revision '+a.xid+' · Record '+a.record)
   line('p','Created '+when(a.created_unix_ns)+' · Modified '+when(a.modified_unix_ns))
   line('p','Original dates go in the local report. Extended attributes are omitted. HFS resource forks are saved separately.')
 }
 if(file.profile){
   line('p',file.profile.width+' × '+file.profile.height+(file.profile.possible_proxy?' · Possible proxy. Another indexed track has a larger frame size, similar timing and the same sample count. The two may be unrelated.':' · Original recording quality unknown.'))
 }
 if(file.samples){
   const total=file.samples.total
   const windows=files().map((f,i)=>({f,i})).filter(({f})=>f.samples&&f.record_id===file.record_id&&f.samples.total===total)
   const bar=line('canvas','Excerpt coverage in video sample order')
   bar.width=1200
   bar.height=16
   const ctx=bar.getContext('2d')
   if(ctx&&total){
     ctx.fillStyle='#dddfdc'
     ctx.fillRect(0,0,bar.width,bar.height)
     for(const {f,i} of windows){
       ctx.fillStyle=i===item?'#125a50':'#8fcaab'
       ctx.fillRect(f.samples.first/total*bar.width,0,f.samples.count/total*bar.width,bar.height)
     }
   }
   const covered=windows.reduce((sum,{f})=>sum+f.samples.count,0)
   line('p',covered+' of '+total+' indexed video samples mapped. Dark green shows this selection. Gray indicates missing or skipped samples. No sound or original timestamps. Playback unverified.')
   for(const {f,i} of windows){
     const first=f.samples.first
     const btn=line('button','Samples '+(first+1)+'–'+(first+f.samples.count))
     btn.setAttribute('aria-pressed',String(i===item))
     btn.disabled=busy
   btn.onclick=()=>preview(i)
   }
 }else if(evidence.tracks.length){
   for(const t of evidence.tracks){
     line('p',t.kind+' · '+t.codec+' · '+t.samples.toLocaleString()+' samples · '+(Number(t.duration_ms)/1000).toFixed(2)+' s')
   }
   if(mode==='fragments')line('p',file.origin==='avc_decode_failed'?'Decode failed. Treat this candidate as damaged.':'The index cannot confirm the origin of the picture or sound.')
 }else if(file.origin==='recycle_pair'){
   line('p','Original location from a Recycle Bin record. The earlier folder identity cannot be verified.')
 }else if(!file.path){
   line('p','The original folder is unknown.')
 }
 if(spans?.[0]){
   const [count,list]=spans
   const details=line('details',''),summary=document.createElement('summary'),ol=document.createElement('ol')
   summary.textContent=count+' source range'+(count===1?'':'s')+' in copy order · bytes, end excluded'+(count>list.length?' · first '+list.length:'')
   for(const [start,stop] of list){
     const li=document.createElement('li')
     li.textContent=start+' → '+stop
     ol.append(li)
   }
   details.append(summary,ol)
 }else if(!file.samples)line('p','Stored in the file record.')
}
async function preview(item){
 if(!current||busy)return
 const g=++previewGeneration
 clearMedia()
 el('preview').hidden=false
 el('preview').textContent='Reading selected file…'
 const f=files()[item]
 const reply=await invoke('preview',{id:current.id,layout:layoutIndex(),item}).catch(()=>null)
 if(g!==previewGeneration)return
 el('preview').hidden=false
 const data=reply?.bytes
 if(!data){el('preview').textContent='Preview unavailable';return}
 const text=new TextDecoder().decode(Uint8Array.from(data)).replace(/[\x00-\x08\x0b-\x1f\x7f]/g,'·')
 const hex=data.slice(0,32).map(b=>b.toString(16).padStart(2,'0')).join(' ')
 const evidence=reply.evidence
 showEvidence(item,evidence,reply.spans)
 const detail=[evidence.format,evidence.result.replaceAll('_',' '),evidence.detail?.replaceAll('_',' '),evidence.dimensions?.join(' × '),evidence.thumbnail?'Embedded image present':'',...evidence.tracks.map(t=>t.codec+' '+(Number(t.duration_ms)/1000).toFixed(2)+' s')].filter(Boolean).join(' · ')
 el('preview').textContent=detail+'\n'+f.origin.replaceAll('_',' ')+' · record '+f.record_id+'\nSHA-256 '+f.sha256+'\n\nFirst '+data.length+' bytes\n'+text+'\n\nHex header\n'+hex
 if(!['image_decoded','index_checked'].includes(evidence.result)||!current)return
 el('visual').hidden=false
 const msg=el('visual-msg')
 if(Number(f.length)>16777216){msg.textContent='Media preview is limited to 16 MiB. Review a separate copy for larger files.';return}
 const payload=await invoke('preview_media',{id:current.id,layout:layoutIndex(),item}).catch(()=>null)
 if(g!==previewGeneration)return
 if(!payload){msg.textContent='The bytes could not be verified. Reopen the source.';return}
 const photo=evidence.result==='image_decoded'
 const media=document.createElement(photo?'img':'video')
 media.oncontextmenu=e=>e.preventDefault()
 if(!photo){
   media.setAttribute('controlsList','nodownload noremoteplayback')
   media.controls=true
   let position=0
   for(const [start,end] of reply.spans[1].slice(0,-1)){
     position+=Number(BigInt(end)-BigInt(start))
     const btn=document.createElement('button'),at=position/Number(f.length)
     btn.textContent='Near join '+Math.round(at*100)+'%'
     btn.title='Approximate position by byte offset. Inspect both sides of the join.'
     btn.onclick=()=>{if(Number.isFinite(media.duration))media.currentTime=Math.max(0,at*media.duration-1)}
     el('joins').append(btn)
   }
   media.muted=true
   media.preload='metadata'
 }else media.alt='Selected JPEG preview'
 media.onerror=()=>{if(g===previewGeneration)msg.textContent='Unable to display the copy. The decoder may be unavailable.'}
 objectURL=URL.createObjectURL(new Blob([payload],{type:photo?'image/jpeg':'video/mp4'}))
 media.src=objectURL
 el('media').replaceChildren(media)
 el('seek').hidden=photo
 msg.textContent=photo?'JPEG decoded from the selected bytes.':'Check several points. Playback alone cannot verify the original clip.'
}
el('size-filter').onchange=el('origin').onchange=el('category').onchange=refresh
el('filter').oninput=refresh
el('layout').onchange=changeLayout
el('all').onchange=()=>{
 for(const i of visible)if(el('all').checked)picked.add(i);else picked.delete(i)
 refresh(true)
}
el('open-task').onclick=async()=>{
 if(busy)return
 controls(true)
 try{
   const hint=await invoke('task_hint')
   if(!hint)return
   if(!modes[hint.mode])throw Error()
   select(hint.mode)
   el('mac-recursive').checked=el('mac-deep').checked=hint.recursive!==false
   el('recursive').checked=hint.recursive!==false
   const scope=hint.recursive!=null?(hint.recursive?' including subfolders':' without subfolders'):''
   el('instructions').textContent='Rescan the same '+hint.input+scope+'. Choose record set '+(hint.layout+1)+' and Load previous selection from this batch. DiskOtter will recheck all '+hint.count+' selections.'
   el('instructions').hidden=false
 }catch{el('status').textContent='Choose a task folder containing scan.json. For older batches, rescan and use Load previous selection.'}
 finally{controls(false);if(search)totals()}
}
for(const btn of document.querySelectorAll('[data-action]'))btn.onclick=async()=>{
 if(!current||busy||!picked.size)return
 const id=current.id,action=btn.dataset.action,msg=el('resultMsg'),box=el('validation')
 controls(true)
 el('checkout').hidden=true
 msg.textContent=action==='check'?'Choose another physical disk. Checking each item and saving the task…':'Choose the original saved task…'
 try{
   const result=await invoke('batch_action',{id,action,layout:layoutIndex(),items:[...picked]})
   if(current?.id!==id)return
   if(!result){msg.textContent='Cancelled.';return}
   if(result.state==='Checked'){
     box.hidden=false
     const list=document.createElement('ol'),title=document.createElement('b')
     title.textContent='DiskOtter-'+result.batch+' · '+result.configuration
     box.replaceChildren(title,list)
     for(const row of result.rows){
       const li=document.createElement('li')
       li.textContent=[files()[row.item].name,row.matched?'Hash matched':'Read or hash failed',row.result.replaceAll('_',' '),row.detail?.replaceAll('_',' '),row.thumbnail?'Embedded image':'',row.decode?.status].filter(Boolean).join(' · ')
       list.append(li)
     }
     msg.textContent='Task saved. '+(Number(result.bytes)/1048576).toFixed(2)+' MiB selected · '+(Number(result.space)/1048576).toFixed(0)+' MiB free. '+(!result.enough?'Choose a larger target. ':result.eligible?'Eligible for test checkout. ':'No purchase available. ')+'A hash match verifies only the selected bytes.'
   }else{
     const labels={Paid:'Authorized. Export separately with the receipt.',Pending:'Pending. Sync after checkout.',Failed:'Payment failed. Contact support for review.',Cancelled:'Order cancelled.',Refunded:'Refund confirmed. Receipt disabled.',Saved:'Verified copies saved. Confirmation is optional.'}
     msg.textContent=(result.delivered?'Delivery confirmation recorded. ':labels[result.state]||result.state)+' · Order '+result.order
     if(result.checkout){el('checkout').hidden=false;el('checkout').value=result.checkout;el('checkout').select();msg.textContent+=' · Copy this Stripe link to your browser.'}
   }
 }catch(e){if(current?.id===id)msg.textContent=(accessErrors[e]||'Stopped. Keep completed files and retry.')+(action==='retry'?' Use the original receipt. If retry fails, request support or a refund.':'')}
 finally{controls(false);if(search)totals()}
}
el('resume').onclick=async()=>{
 if(!current||busy||!search)return
 const ticket=current,layout=layoutIndex()
 controls(true)
 el('layout').disabled=true
 el('resultMsg').textContent='Choose a prior DiskOtter batch folder. The current scan will be compared before restoring selections.'
 try{
   const selection=await invoke('load_batch',{id:ticket.id,layout})
   if(current!==ticket)return
   if(selection){
     picked=new Set(selection)
     resetFolders()
     el('filter').value=el('category').value=el('origin').value=''
     refresh()
     el('resultMsg').textContent='Selection matched. Review it and choose Save. Select the parent of the previous batch folder to skip verified files.'
   }else el('resultMsg').textContent='No selection loaded.'
 }catch(e){if(current===ticket)el('resultMsg').textContent=accessErrors[e]||'Selection mismatch. Rescan the unchanged source with the same scope and record set.'}
 finally{el('layout').disabled=false;controls(false);if(search)totals()}
}
el('save').onclick=async()=>{
 if(!search||busy||!current)return
 const id=current.id
 controls(true)
 el('layout').disabled=el('save').disabled=true
 el('resultMsg').textContent='Choose another physical disk. Each copy will be read back and checked.'
 try{
   const count=await invoke('save_candidates',{id,layout:layoutIndex(),items:[...picked]})
   if(current?.id===id)el('resultMsg').textContent=count?count+' copies verified. See DiskOtter-verified.json in the batch folder for sizes and SHA-256 checksums.':'Save cancelled.'
 }catch(e){
   const errors={report_failed:'The verification report could not be saved. Keep any completed files and retry.',source_changed:'The source allocation or file contents changed. Scan again.',already_exists:'A file in this batch has changed. Nothing was overwritten. Choose a fresh destination.',same_disk:'Select a different physical drive.',unknown_disk:'Cannot verify the physical drive. Choose a direct local disk.',no_space:'Insufficient free space.',verify_failed:'Verification failed. The incomplete copy was discarded.'}
   if(current?.id===id)el('resultMsg').textContent=errors[e]||accessErrors[e]||'Save stopped. Completed files are still on the destination.'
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
const dirSize=250
let dirPage=0,matchingDirs=[]
function renderDirs(keep=''){
 const start=dirPage*dirSize
 const nodes=document.createDocumentFragment()
 for(const i of matchingDirs.slice(start,start+dirSize))nodes.append(new Option('/'+dirs[i],String(i)))
 el('scope-folder').replaceChildren(nodes)
 el('scope-folder').value=keep
 el('more-folders').hidden=matchingDirs.length<=dirSize
 el('dirs-page').textContent=(dirPage+1)+' / '+Math.ceil(matchingDirs.length/dirSize)+' · '+matchingDirs.length+' folders'
 el('dirs-back').disabled=busy||!dirPage
 el('dirs-next').disabled=busy||start+dirSize>=matchingDirs.length
 describeScope()
 if(!matchingDirs.length)el('scope-hint').textContent='No matching directories. Try another name.'
}
el('dirs-back').onclick=()=>{dirPage--;renderDirs()}
el('dirs-next').onclick=()=>{dirPage++;renderDirs()}
function filterDirs(keep=''){
 const q=el('folder-query').value.toLowerCase().trim()
 matchingDirs=[]
 dirs.forEach((name,i)=>{if(!q||name.toLowerCase().includes(q))matchingDirs.push(i)})
 const index=keep===''?-1:matchingDirs.indexOf(Number(keep))
 dirPage=Math.floor(Math.max(0,index)/dirSize)
 renderDirs(keep)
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
   el('status').textContent='Cannot verify this folder. Choose the source again.'
 }finally{el('progress').hidden=true;controls(false)}
}
el('folder-query').oninput=()=>filterDirs()
el('scope-folder').onchange=el('recursive').onchange=describeScope
el('scan-scope').onclick=scanScope
el('rescope').onclick=changeScope
boot().catch(()=>{el('status').textContent='Workspace unavailable'})
