// A single set of media controls for local video blobs and the web examples.
;(() => {
  'use strict'
  const {create,label} = OtterUI
  const paths = {
    play:'M6 4L19 12 6 20Z',pause:'M7 4V20M16 4V20',
    sound:'M3 9H7L12 5V19L7 15H3ZM16 8Q20 12 16 16M19 5Q25 12 19 19',
    mute:'M3 9H7L12 5V19L7 15H3ZM16 9L22 15M16 15L22 9',
    full:'M3 9V4H9M15 4H21V9M3 15V20H9M15 20H21V15',
    exit:'M3 9H9V4M15 4V9H21M3 15H9V20M15 20V15H21'
  }
  function icon(node,name,copy) {
    if (node.dataset.icon !== name) {
      node.dataset.icon = name
      const svg = document.createElementNS('http://www.w3.org/2000/svg','svg')
      svg.setAttribute('viewBox','0 0 24 24')
      svg.setAttribute('aria-hidden','true')
      const path = document.createElementNS(svg.namespaceURI,'path')
      path.setAttribute('d',paths[name])
      svg.append(path)
      node.replaceChildren(svg)
    }
    node.setAttribute('aria-label',copy)
    node.dataset.tip = copy
  }
  const time = t => Number.isFinite(t) ? Math.floor(t/60)+':'+String(Math.floor(t%60)).padStart(2,'0') : '–:––'
  function player(video) {
    const frame = create('div','ot-player')
    const bar = create('div','ot-transport')
    const elapsed = create('span')
    function button() {
      const b = create('button','btn btn-ghost')
      b.type='button'
      return b
    }
    function range() {
      const r = create('input','range range-primary range-xs')
      r.type='range'
      r.min='0'
      r.max='1000'
      return r
    }
    const play=button(),sound=button(),full=button(),seek=range(),volume=range()
    volume.classList.add('ot-volume')
    video.playsInline=true
    const paint = () => {
      const ready=Number.isFinite(video.duration) && video.duration>0
      seek.disabled=!ready
      seek.value=ready ? Math.round(1000*video.currentTime/video.duration) : 0
      elapsed.textContent=time(video.currentTime)+' / '+time(video.duration)
      seek.setAttribute('aria-valuetext',elapsed.textContent)
      volume.value=video.muted ? 0 : video.volume*1000
      const muted=video.muted || video.volume===0
      icon(play,video.paused?'play':'pause',video.paused?label('Play','播放'):label('Pause','暂停'))
      icon(sound,muted?'mute':'sound',muted?label('Unmute','打开声音'):label('Mute','静音'))
      seek.setAttribute('aria-label',label('Seek','播放进度'))
      volume.setAttribute('aria-label',label('Volume','音量'))
      const active=frame.matches(':fullscreen') || frame.classList.contains('ot-large')
      icon(full,active?'exit':'full',active?label('Exit full screen','退出全屏'):label('Full screen','全屏'))
    }
    const toggle = () => {
      if (video.paused) video.play().catch(paint)
      else video.pause()
    }
    video.addEventListener('click',toggle)
    play.onclick=toggle
    sound.onclick=()=>{video.muted=!video.muted && video.volume>0;if(!video.volume)video.volume=1}
    volume.oninput=()=>{video.volume=volume.value/1000;video.muted=!video.volume}
    seek.oninput=()=>{if(Number.isFinite(video.duration))video.currentTime=seek.value*video.duration/1000}
    full.onclick=async()=>{
      if(document.fullscreenElement===frame) return document.exitFullscreen()
      if(frame.classList.contains('ot-large'))frame.classList.remove('ot-large')
      else {
        try {await frame.requestFullscreen()}
        catch {frame.classList.add('ot-large')}
      }
      paint()
    }
    frame.onkeydown=e=>{
      if(e.key==='Escape'){frame.classList.remove('ot-large');paint()}
    }
    frame.addEventListener('fullscreenchange',paint)
    for(const name of ['timeupdate','play','pause','ended','volumechange','durationchange','emptied','loadedmetadata'])
      video.addEventListener(name,paint)
    frame.refreshLabels=paint
    bar.append(play,elapsed,seek,sound,volume,full)
    frame.append(video,bar)
    paint()
    return frame
  }
  OtterUI.player=player
  for(const media of document.querySelectorAll('video[data-player]')){
    const marker = document.createComment('player')
    media.before(marker)
    marker.replaceWith(player(media))
  }
})()
