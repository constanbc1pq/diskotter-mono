//! Application-owned native labels. No renderer-supplied dialog text or paths.
use std::sync::atomic::{AtomicBool, Ordering};

static CHINESE: AtomicBool = AtomicBool::new(false);

pub fn set(window: &tauri::WebviewWindow, language: &str) -> Result<(), &'static str> {
    let chinese = match language {
        "zh-CN" => true,
        "en" => false,
        _ => return Err("invalid_language"),
    };
    window
        .set_title(if chinese {
            "DiskOtter · 数据恢复"
        } else {
            "DiskOtter · Data Recovery"
        })
        .map_err(|_| "window_unavailable")?;
    #[cfg(target_os = "macos")]
    install_menu(window, chinese).map_err(|_| "menu_unavailable")?;
    CHINESE.store(chinese, Ordering::Release);
    Ok(())
}

macro_rules! labels {
    ($($name:ident: $en:literal, $zh:literal;)*) => {$(
        pub fn $name()->&'static str{
            if CHINESE.load(Ordering::Acquire){$zh}else{$en}
        }
    )*}
}
labels! {
    local_folder:"Choose the original local folder","选择文件原来所在的本地文件夹";
    earlier_folder:"Choose the same folder in a previous backup","在旧备份中选择对应的文件夹";
    video:"Video copy","视频副本";
    image:"Raw disk image","原始磁盘镜像";
    batch:"Choose a previous DiskOtter batch folder on another disk","在另一块磁盘上选择之前的 DiskOtter 批次文件夹";
    task:"Choose a saved DiskOtter task","选择已保存的 DiskOtter 任务";
    save_task:"Save the task and validation log on another physical disk","在另一块物理磁盘上保存任务和验证日志";
    original_batch:"Select the original DiskOtter batch folder","选择原 DiskOtter 批次文件夹";
    copy:"Choose a destination folder on another physical disk","在另一块物理磁盘上选择存放副本的文件夹";
    destination:"Select a folder on a separate physical disk","在另一块物理磁盘上选择文件夹";
    image_target:"Choose another physical disk for the full image","选择另一块物理磁盘来保存整盘镜像";
}
#[cfg(target_os = "macos")]
labels! {
    finder:"Choose a folder on this Mac or an external drive","选择本机或外接磁盘上的文件夹";
    logical:"Choose a readable local backup folder","选择本地可读的备份文件夹";
    deep:"Check earlier APFS records on the startup data volume? Reads container metadata and only matching candidate contents using existing permissions. The running system may still write to the disk. No changes to security settings.","在启动数据卷上查找 APFS 历史记录吗？将使用已有权限读取容器元数据，仅读取匹配的候选文件内容。运行中的系统仍会写入磁盘。不会修改安全设置。";
    mount:"Temporarily mount this existing snapshot read-only? macOS may ask for administrator authorization. No snapshot will be created or deleted.","临时以只读方式挂载这一已有快照吗？macOS 可能请求管理员授权。不会创建或删除快照。";
    logical_source:"Authorized local copy","已授权的本地副本";
    whole:"Entire physical disk","整个物理磁盘";
    eligible:"All eligible volumes on this disk","此磁盘上的全部合格卷";
    selected:"Selected volume or partition","所选卷或分区";
    read:"Allow read-only access for this session? Folder search reads volume metadata. Cancel the task or disconnect the drive to end access.","允许本次任务只读访问吗？搜索文件夹需要读取卷元数据。取消任务或断开设备后授权失效。";
    confirm:"Continue","继续";
    cancel:"Cancel","取消";
    access:"DiskOtter · Read-only access","DiskOtter · 只读访问";
    enable:"Request the signed read-only service?","申请启用已签名的只读服务吗？";
    revoke:"End the task and unregister the service?","结束当前任务并撤销只读服务吗？";
    isolate:"Confirm the original device is disconnected or isolated. Save to a disk separate from the image.","请确认原始介质已断开或隔离，并选择与镜像所在磁盘不同的物理磁盘。";
    save:"DiskOtter · Save copies","DiskOtter · 另存副本";
    ordinary:"Save as ordinary files? Extended attributes and package behavior are not restored. HFS resource forks are saved as separate .rsrc files. Available dates are kept in the report.","以普通文件另存吗？扩展属性和文件包行为不会还原。HFS 资源分叉将单独保存为 .rsrc 文件，能确认的时间会写入报告。";
}

// Keep AppKit's standard commands and keyboard shortcuts. The default Tauri
// menu hardcodes several English headings even on a Chinese system.
#[cfg(target_os = "macos")]
fn install_menu(window: &tauri::WebviewWindow, zh: bool) -> tauri::Result<()> {
    use tauri::{
        menu::{
            AboutMetadata, Menu, PredefinedMenuItem as Item, Submenu, HELP_SUBMENU_ID,
            WINDOW_SUBMENU_ID,
        },
        Manager,
    };
    let app = window.app_handle();
    let label = |en: &'static str, cn: &'static str| if zh { cn } else { en };
    let about = AboutMetadata {
        name: Some("DiskOtter".into()),
        version: Some(app.package_info().version.to_string()),
        ..Default::default()
    };
    let application = Submenu::with_items(
        app,
        "DiskOtter",
        true,
        &[
            &Item::about(
                app,
                Some(label("About DiskOtter", "关于 DiskOtter")),
                Some(about),
            )?,
            &Item::separator(app)?,
            &Item::services(app, Some(label("Services", "服务")))?,
            &Item::separator(app)?,
            &Item::hide(app, Some(label("Hide DiskOtter", "隐藏 DiskOtter")))?,
            &Item::hide_others(app, Some(label("Hide Others", "隐藏其他应用")))?,
            &Item::separator(app)?,
            &Item::quit(app, Some(label("Quit DiskOtter", "退出 DiskOtter")))?,
        ],
    )?;
    let close = Some(label("Close Window", "关闭窗口"));
    let file = Submenu::with_items(
        app,
        label("File", "文件"),
        true,
        &[&Item::close_window(app, close)?],
    )?;
    let edit = Submenu::with_items(
        app,
        label("Edit", "编辑"),
        true,
        &[
            &Item::undo(app, Some(label("Undo", "撤销")))?,
            &Item::redo(app, Some(label("Redo", "重做")))?,
            &Item::separator(app)?,
            &Item::cut(app, Some(label("Cut", "剪切")))?,
            &Item::copy(app, Some(label("Copy", "复制")))?,
            &Item::paste(app, Some(label("Paste", "粘贴")))?,
            &Item::select_all(app, Some(label("Select All", "全选")))?,
        ],
    )?;
    let view = Submenu::with_items(
        app,
        label("View", "显示"),
        true,
        &[&Item::fullscreen(
            app,
            Some(label("Toggle Full Screen", "切换全屏显示")),
        )?],
    )?;
    let windows = Submenu::with_id_and_items(
        app,
        WINDOW_SUBMENU_ID,
        label("Window", "窗口"),
        true,
        &[
            &Item::minimize(app, Some(label("Minimize", "最小化")))?,
            &Item::maximize(app, Some(label("Zoom", "缩放")))?,
            &Item::separator(app)?,
            &Item::close_window(app, close)?,
        ],
    )?;
    let help = Submenu::with_id_and_items(app, HELP_SUBMENU_ID, label("Help", "帮助"), true, &[])?;
    app.set_menu(Menu::with_items(
        app,
        &[&application, &file, &edit, &view, &windows, &help],
    )?)?;
    Ok(())
}
