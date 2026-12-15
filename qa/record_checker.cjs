// Capture only built-in fixtures in an offline browser. No desktop or user files.
const {chromium}=require('playwright-core')
const {spawn}=require('node:child_process')
const {once}=require('node:events')
const {pathToFileURL}=require('node:url')
const path=require('node:path')
const fs=require('node:fs')
const wait=ms=>new Promise(resolve=>setTimeout(resolve,ms))
const out=path.resolve(process.argv[2])
async function record(browser, sample, expected){
 const page=await browser.newPage({viewport:{width:1280,height:800}})
 page.setDefaultTimeout(5000)
 const url=pathToFileURL(path.resolve('apps/web/dist/zh/tools/mp4-check/index.html')).href
 await page.context().setOffline(true)
 await page.goto(url)
 await page.evaluate(()=>document.fonts.ready)
 const file=path.join(out,sample+'.mp4')
 const proc=spawn('ffmpeg',['-nostdin','-v','error','-n','-framerate','10','-f','image2pipe','-i','pipe:0','-pix_fmt','yuv420p','-movflags','+faststart','-c:v','libx264','-threads','2','-crf','17',file],{stdio:['pipe','ignore','inherit']})
 const closed=once(proc,'close')
 let running=true
 const stream=(async()=>{
   while(running){
     const start=Date.now()
     const frame=await page.screenshot({type:'jpeg',quality:96})
     if(!proc.stdin.write(frame))await once(proc.stdin,'drain')
     await wait(Math.max(1,100-(Date.now()-start)))
   }
 })()
 try{
   await wait(1300)
   await page.hover('#'+sample)
   await wait(450)
   await page.click('#'+sample)
   await page.waitForSelector('#result[data-state="'+expected+'"]:visible')
   await page.locator('#result').evaluate(el=>el.scrollIntoView({behavior:'smooth',block:'center'}))
   await wait(2600)
   if(sample==='example'){
     await page.click('#preview')
     await page.waitForSelector('#video:visible')
     await page.locator('#video').evaluate(el=>el.scrollIntoView({behavior:'smooth',block:'center'}))
     await wait(1500)
     await page.click('[data-position="0.5"]')
     await wait(1000)
   }
   const d=page.waitForEvent('download')
   await page.click('#save')
   const report=JSON.parse(fs.readFileSync(await (await d).path(),'utf8'))
   if(report.checks.structure!==expected)throw Error('report mismatch')
   await wait(900)
   await page.click('#reset')
   await wait(600)
 }finally{
   running=false
   await stream
   proc.stdin.end()
   if((await closed)[0]!==0)throw Error('encoder failed')
   await page.close()
 }
}
;(async()=>{
 fs.mkdirSync(out,{recursive:true})
 const browser=await chromium.launch({channel:'chrome'})
 try{
   await record(browser,'example','structure_readable')
   await record(browser,'broken','suspicious')
 }finally{await browser.close()}
})().catch(e=>{console.error(e);process.exitCode=1})
