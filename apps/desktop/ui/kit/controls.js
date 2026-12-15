// DiskOtter shared, offline daisyUI controls. Values and events are synchronous
// so that scope changes can invalidate a recovery job before its next read.
;(() => {
  'use strict'
  const create = (tag, classes = '') => {
    const node = document.createElement(tag)
    if (classes) node.className = classes
    return node
  }
  const zh = () => document.documentElement.lang.startsWith('zh')
  const label = (en, cn) => zh() ? cn : en
  const emit = (node, name) => node.dispatchEvent(new Event(name, {bubbles:true}))
  const identify = node => node.id || (node.id = 'ot-control-' + ++sequence)
  let sequence = 0
  function bindLabel(node) {
    const wrapper = node.closest('label')
    const explicit = node.id && document.querySelector('label[for="'+CSS.escape(node.id)+'"]')
    const target = explicit || wrapper
    if (!target) return
    if (!node.hasAttribute('aria-label') && !node.hasAttribute('data-aria-label')) {
      node.setAttribute('aria-labelledby', identify(target))
    }
    target.addEventListener('click', event => {
      if (node.disabled || node.contains(event.target) || event.target.closest('button,a,input,textarea')) return
      event.preventDefault()
      node.focus()
      node.click()
    })
  }
  class Field extends HTMLElement {
    get disabled() { return this.hasAttribute('disabled') }
    set disabled(value) { this.toggleAttribute('disabled', Boolean(value)) }
    connectedCallback() {
      if (!this.initialized) {
        this.initialized = true
        bindLabel(this)
        this.setup()
      }
      this.sync()
    }
    attributeChangedCallback() { if(this.initialized) this.sync() }
    sync() {
      this.tabIndex = this.disabled ? -1 : 0
      this.setAttribute('aria-disabled', String(this.disabled))
    }
    commit() {
      emit(this, 'input')
      emit(this, 'change')
    }
  }

  class Check extends Field {
    static observedAttributes = ['checked','disabled','mixed']
    get checked() { return this.hasAttribute('checked') }
    set checked(value) { this.toggleAttribute('checked', Boolean(value)) }
    get indeterminate() { return this.hasAttribute('mixed') }
    set indeterminate(value) { this.toggleAttribute('mixed', Boolean(value)) }
    setup() {
      this.setAttribute('role','checkbox')
      this.classList.add('checkbox','checkbox-primary')
      this.addEventListener('click', () => {
        if (this.disabled) return
        this.indeterminate = false
        this.checked = !this.checked
        this.commit()
      })
      this.addEventListener('keydown', e => {
        if (e.key === ' ') {
          e.preventDefault()
          if (!e.repeat) this.click()
        }
      })
    }
    sync() {
      super.sync()
      this.setAttribute('aria-checked',this.indeterminate ? 'mixed' : String(this.checked))
    }
  }

  const option = (text, value) => {
    const item = create('ot-option')
    item.textContent = text
    item.setAttribute('value', String(value))
    return item
  }
  let popupOwner
  const closePopup = () => popupOwner?.close()
  function reveal(list, item) {
    if (!item) return
    const y = item.offsetTop
    if (y < list.scrollTop) list.scrollTop = y
    if (y + item.offsetHeight > list.scrollTop + list.clientHeight)
      list.scrollTop = y + item.offsetHeight - list.clientHeight
  }
  class Picker extends Field {
    static observedAttributes = ['disabled','hidden']
    index = 0
    get options() { return this.children }
    get selectedIndex() { return this.options[this.index] ? this.index : -1 }
    get selectedOption() { return this.options[this.index] }
    get value() { return this.selectedOption?.getAttribute('value') ?? this.selectedOption?.textContent ?? '' }
    set value(value) {
      this.index = Array.prototype.findIndex.call(this.options, o => (o.getAttribute('value') ?? o.textContent) === String(value))
      this.close()
      this.paint()
    }
    add(item) {
      this.append(item)
      if (this.childElementCount === 1) {
        this.index = 0
        this.paint()
      }
    }
    replaceChildren(...items) {
      this.close()
      super.replaceChildren(...items)
      this.index = 0
      this.paint()
    }
    setup() {
      this.inline = this.hasAttribute('size')
      this.setAttribute('role',this.inline ? 'listbox':'combobox')
      this.classList.add(this.inline ? 'ot-list' : 'select')
      if (!this.inline) {
        this.setAttribute('aria-haspopup','listbox')
        this.setAttribute('aria-expanded','false')
      }
      this.addEventListener('keydown', e => this.key(e))
      this.addEventListener('click', e => {
        if (this.disabled) return
        if (this.inline) {
          const item = e.target.closest('ot-option')
          if (item) this.choose(Array.prototype.indexOf.call(this.options,item))
        } else if (this.popup) this.close()
        else this.show()
      })
      this.addEventListener('blur', () => this.close())
      this.observer = new MutationObserver(() => {
        this.paint()
        if (this.popup) this.fillMenu()
      })
    }
    connectedCallback() {
      super.connectedCallback()
      this.observer.observe(this, {childList:true, characterData:true, subtree:true})
    }
    disconnectedCallback() {
      this.close()
      this.observer?.disconnect()
    }
    sync() {
      super.sync()
      if (this.disabled || this.hidden) this.close()
      this.paint()
    }
    paint() {
      if (!this.initialized) return
      if (!this.inline) {
        this.dataset.caption = this.selectedOption?.textContent || '—'
        return
      }
      for (const item of this.options) {
        item.setAttribute('role','option')
        item.setAttribute('aria-selected',String(item === this.selectedOption))
      }
      if (this.selectedOption) {
        this.setAttribute('aria-activedescendant',identify(this.selectedOption))
        reveal(this,this.selectedOption)
      } else this.removeAttribute('aria-activedescendant')
    }
    show() {
      if (this.disabled || !this.options.length || this.inline) return
      closePopup()
      this.focus({preventScroll:true})
      popupOwner = this
      this.popup = create('div','ot-menu')
      this.popup.setAttribute('role','listbox')
      for (const name of ['aria-label','aria-labelledby']) {
        if (this.hasAttribute(name)) this.popup.setAttribute(name,this.getAttribute(name))
      }
      this.setAttribute('aria-controls',identify(this.popup))
      this.setAttribute('aria-expanded','true')
      this.popup.addEventListener('mousedown', e => e.preventDefault())
      this.popup.addEventListener('click', e => {
        const row = e.target.closest('[role=option]')
        if (row) this.choose(Number(row.dataset.index))
      })
      document.body.append(this.popup)
      this.active = Math.max(this.selectedIndex,0)
      this.fillMenu()
    }
    fillMenu() {
      const menu = this.popup
      const nodes = document.createDocumentFragment()
      for (let i=0; i<this.options.length; i++) {
        const row = create('div')
        row.setAttribute('role','option')
        row.setAttribute('aria-selected',String(i===this.index))
        row.dataset.index = String(i)
        row.textContent = this.options[i].textContent
        nodes.append(row)
      }
      menu.replaceChildren(nodes)
      this.positionMenu()
      if(this.popup) this.highlight(this.active)
    }
    positionMenu() {
      const menu = this.popup
      const r = this.getBoundingClientRect()
      if (!r.width || r.bottom<0 || r.top>innerHeight) { this.close(); return }
      const width = Math.min(Math.max(r.width,190),innerWidth-20)
      const above = innerHeight-r.bottom < 225 && r.top > innerHeight-r.bottom
      Object.assign(menu.style,{
        left:Math.max(10,Math.min(r.left,innerWidth-width-10))+'px',
        width:width+'px',
        maxHeight:Math.max(40,Math.min(308,(above ? r.top : innerHeight-r.bottom)-16))+'px',
        top:above ? 'auto':r.bottom+5+'px',
        bottom:above ? innerHeight-r.top+5+'px':'auto'
      })
    }
    highlight(index) {
      this.active = index
      const row = this.popup.children[index]
      if (!row) return
      this.popup.querySelector('.active')?.classList.remove('active')
      row.classList.add('active')
      this.setAttribute('aria-activedescendant',identify(row))
      reveal(this.popup,row)
    }
    close() {
      if (!this.popup) return
      this.popup.remove()
      this.popup = null
      popupOwner = null
      this.setAttribute('aria-expanded','false')
      this.removeAttribute('aria-controls')
      this.removeAttribute('aria-activedescendant')
    }
    choose(index) {
      this.close()
      if (this.disabled || !this.options[index] || this.index === index) return
      this.index = index
      this.paint()
      this.commit()
    }
    key(e) {
      if (this.disabled || e.isComposing || !this.options.length) return
      const n = this.options.length
      if (e.key==='Escape' && this.popup) {
        e.preventDefault()
        e.stopPropagation()
        this.close()
        return
      }
      if (e.key==='Tab') { this.close(); return }
      if (!this.inline && ['Enter',' ','ArrowDown','ArrowUp'].includes(e.key) && !this.popup) {
        e.preventDefault()
        this.show()
        return
      }
      if (this.popup && ['Enter',' '].includes(e.key)) {
        e.preventDefault()
        this.choose(this.active)
        return
      }
      const current = this.popup ? this.active : this.selectedIndex
      let next
      if (e.key==='ArrowDown') next = current+1
      else if (e.key==='ArrowUp') next = current-1
      else if (e.key==='Home') next = 0
      else if (e.key==='End') next = n-1
      else if (e.key==='PageDown') next = current+5
      else if (e.key==='PageUp') next = current-5
      else if (e.key.length===1 && !e.ctrlKey && !e.metaKey && !e.altKey && e.key!==' ') {
        this.prefix = (this.prefix || '') + e.key.toLocaleLowerCase()
        clearTimeout(this.typeTimer)
        this.typeTimer = setTimeout(() => this.prefix='',650)
        const index = Array.prototype.findIndex.call(this.options, item =>
          item.textContent.trim().toLocaleLowerCase().startsWith(this.prefix))
        if (index<0) return
        next = index
      } else return
      e.preventDefault()
      next = Math.min(n-1,Math.max(0,next))
      if (this.popup) this.highlight(next)
      else this.choose(next)
    }
  }

  class Panel extends HTMLElement {
    static observedAttributes = ['open']
    get open() { return this.hasAttribute('open') }
    set open(value) { this.toggleAttribute('open', Boolean(value)) }
    attributeChangedCallback() { this.firstElementChild?.setAttribute('aria-expanded',String(this.open)) }
  }
  class Summary extends HTMLElement {
    connectedCallback() {
      this.tabIndex = 0
      this.setAttribute('role','button')
      this.setAttribute('aria-expanded',String(this.parentElement.open))
      this.onclick = () => { this.parentElement.open = !this.parentElement.open }
      this.onkeydown = event => {
        if (event.key==='Enter' || event.key===' ') {
          event.preventDefault()
          if (!event.repeat) this.click()
        }
      }
    }
  }
  class Progress extends HTMLElement {
    static observedAttributes = ['value','max']
    get value() { return Number(this.getAttribute('value')) }
    set value(n) { this.setAttribute('value',String(n)) }
    connectedCallback() {
      this.classList.add('progress','progress-primary')
      this.setAttribute('role','progressbar')
      this.attributeChangedCallback()
    }
    attributeChangedCallback() {
      const max = Math.max(1, Number(this.getAttribute('max'))||100)
      const value = Math.min(max, Math.max(0,this.value || 0))
      this.setAttribute('aria-valuemax',String(max))
      if (this.hasAttribute('value')) this.setAttribute('aria-valuenow',String(value))
      else this.removeAttribute('aria-valuenow')
      this.style.setProperty('--ot-complete',value/max*100+'%')
    }
  }

  for (const [name, component] of Object.entries({
    check:Check, select:Picker, panel:Panel, summary:Summary, progress:Progress
  })) customElements.define('ot-'+name, component)

  document.addEventListener('pointerdown', e => {
    if (popupOwner && !popupOwner.contains(e.target) && !popupOwner.popup.contains(e.target)) closePopup()
  },true)
  document.addEventListener('scroll', e => {
    if (popupOwner && !popupOwner.popup.contains(e.target)) popupOwner.positionMenu()
  },true)
  window.addEventListener('resize',() => popupOwner?.positionMenu())
  window.addEventListener('blur',closePopup)

  function search(input) {
    const box = create('div','ot-search')
    if (!input.placeholder) input.placeholder=' '
    const clear = create('button','btn btn-ghost ot-clear')
    clear.type = 'button'
    clear.textContent = '×'
    clear.setAttribute('aria-label',label('Clear search','清空搜索'))
    input.addEventListener('keydown', e => {
      if(e.key==='Escape' && input.value){ e.preventDefault(); clear.click() }
    })
    clear.onclick = () => {
      if (input.disabled) return
      input.value=''
      input.focus()
      emit(input,'input')
    }
    input.before(box)
    box.append(input,clear)
  }
  for (const field of document.querySelectorAll('input[role=searchbox]')) search(field)

  let hint
  function hideHint() { hint?.remove(); hint = null }
  function showHint(e) {
    if (!(e.target instanceof Element)) return
    const target = e.target.closest('[data-tip]')
    hideHint()
    if (!target || popupOwner || !target.dataset.tip) return
    hint = create('div','ot-hint')
    hint.setAttribute('role','tooltip')
    hint.textContent = target.dataset.tip
    document.body.append(hint)
    const r = target.getBoundingClientRect()
    hint.style.left = Math.max(8,Math.min(innerWidth-hint.offsetWidth-8, r.left))+'px'
    hint.style.top = (r.top > hint.offsetHeight+10 ? r.top-hint.offsetHeight-6 : r.bottom+6)+'px'
  }
  for (const name of ['mouseover','focusin']) document.addEventListener(name,showHint)
  for (const name of ['mouseout','focusout','pointerdown','scroll','keydown']) document.addEventListener(name,hideHint,true)

  // Confirmation for non-privileged actions such as replacing saved progress.
  function confirmAction(message,heading) {
    const prior = document.activeElement
    const dialog = create('dialog','ot-confirm')
    const title = create('h3')
    title.id = identify(title)
    title.textContent = heading || label('Confirm change','确认操作')
    dialog.setAttribute('aria-labelledby',title.id)
    const body = create('p')
    body.textContent = message
    dialog.setAttribute('aria-describedby',identify(body))
    const cancel = create('button','btn btn-ghost')
    const proceed = create('button','btn btn-primary')
    cancel.textContent = label('Cancel','取消')
    proceed.textContent = label('Continue','继续')
    cancel.onclick = () => dialog.close('cancel')
    proceed.onclick = () => dialog.close('yes')
    dialog.append(title,body,cancel,proceed)
    document.body.append(dialog)
    return new Promise(resolve => {
      dialog.onclose = () => {
        dialog.remove()
        prior?.focus()
        resolve(dialog.returnValue==='yes')
      }
      dialog.showModal()
      cancel.focus()
    })
  }
  window.OtterUI = {option,confirmAction,create,label}
})()
