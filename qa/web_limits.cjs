// Use only generated fixture paths. Sparse files are created exclusively with wx.
const {chromium}=require('playwright-core')
const fs=require('node:fs')
const path=require('node:path')
const {pathToFileURL}=require('node:url')
const assert=require('node:assert/strict')
const base=path.resolve(process.argv[2])
async function check(){
 const clip=fs.readFileSync(path.join(base,'normal-01.mp4'))
 const pos=clip.indexOf('mdat')
 assert.ok(pos>clip.indexOf('moov')&&pos>8)
 clip.writeUInt32BE(0,pos-4)
 const browser=await chromium.launch({channel:'chrome'})
 try{
   const page=await browser.newPage()
   const url=pathToFileURL(path.resolve('apps/web/dist/en/tools/mp4-check/index.html')).href
   await page.goto(url)
   await page.context().setOffline(true)
   console.log('Chrome',browser.version(),'time includes worker construction')
   for(const gib of [1,4,8]){
     const temp=fs.mkdtempSync(path.join(base,'sparse-'))
     const f=path.join(temp,'clip.mp4')
     try{
       fs.writeFileSync(f,clip,{flag:'wx'})
       fs.truncateSync(f,gib*2**30)
       const durations=[]
       let cancel=0,total=0
       for(let i=0;i<10;i++){
         await page.evaluate(()=>{window.t0=performance.now()})
         await page.setInputFiles('#file',f)
         const m=await page.waitForFunction(()=>result?.checks?.structure==='structure_readable'?{ms:performance.now()-window.t0,coverage:result.coverage}:null,null,{timeout:10000})
         const {ms,coverage}=await m.jsonValue()
         assert.equal(coverage.length,String(gib*2**30))
         total=Math.max(total,Number(coverage.bytes_read))
         durations.push(Math.round(ms))
         await page.evaluate(()=>el('reset').click())
       }
       cancel=await page.evaluate(()=>{
         const start=performance.now()
         el('example').click()
         el('cancel').click()
         if(active||result||el('status').textContent!=='Check cancelled')throw Error('cancel failed')
         return performance.now()-start
       })
       console.log(JSON.stringify({gib,durations,readMax:total,cancelMs:Math.ceil(cancel)}))
       assert.ok(total<=64*2**20&&cancel<1000&&Math.max(...durations)<5000)
     }finally{fs.rmSync(f,{force:true});fs.rmdirSync(temp)}
   }
 }finally{await browser.close()}
}
check().catch(e=>{console.error(e);process.exitCode=1})
