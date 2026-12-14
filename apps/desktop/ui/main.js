window.__TAURI__.core.invoke('workspace_ready').then(x => document.querySelector('#state').textContent = x);
