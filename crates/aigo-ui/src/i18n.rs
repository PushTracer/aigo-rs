//! Internationalization string table (`ZhCn`, `ZhTw`, `EnUs`) for the sleek 5-tab UI.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Language {
    #[default]
    ZhCn,
    ZhTw,
    EnUs,
}

impl Language {
    pub const fn label(self) -> &'static str {
        match self {
            Self::ZhCn => "简体中文",
            Self::ZhTw => "繁體中文",
            Self::EnUs => "English",
        }
    }

    pub const fn next(self) -> Self {
        match self {
            Self::ZhCn => Self::ZhTw,
            Self::ZhTw => Self::EnUs,
            Self::EnUs => Self::ZhCn,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct UiStrings {
    pub nav_overview: &'static str,
    pub nav_media: &'static str,
    pub nav_editor: &'static str,
    pub nav_sysinfo: &'static str,
    pub nav_settings: &'static str,
    pub connected: &'static str,
    pub disconnected: &'static str,
    pub btn_resume: &'static str,
    pub btn_suspend: &'static str,
    pub btn_undo: &'static str,
    pub btn_redo: &'static str,
    pub btn_osd_toggle: &'static str,
}

impl UiStrings {
    pub const fn for_lang(lang: Language) -> Self {
        match lang {
            Language::ZhCn => Self {
                nav_overview: "冷头总览",
                nav_media: "画面裁剪",
                nav_editor: "自由排版",
                nav_sysinfo: "硬件监控",
                nav_settings: "系统与诊断",
                connected: "已连接",
                disconnected: "未连接",
                btn_resume: "唤醒亮屏",
                btn_suspend: "休眠息屏",
                btn_undo: "撤销",
                btn_redo: "重做",
                btn_osd_toggle: "OSD 开关",
            },
            Language::ZhTw => Self {
                nav_overview: "冷頭總覽",
                nav_media: "畫面裁剪",
                nav_editor: "自由排版",
                nav_sysinfo: "硬體監控",
                nav_settings: "系統與診斷",
                connected: "已連線",
                disconnected: "未連線",
                btn_resume: "喚醒亮屏",
                btn_suspend: "休眠息屏",
                btn_undo: "復原",
                btn_redo: "重做",
                btn_osd_toggle: "OSD 開關",
            },
            Language::EnUs => Self {
                nav_overview: "Overview",
                nav_media: "Media & Crop",
                nav_editor: "Studio",
                nav_sysinfo: "Telemetry",
                nav_settings: "System",
                connected: "Online",
                disconnected: "Offline",
                btn_resume: "Wake",
                btn_suspend: "Sleep",
                btn_undo: "Undo",
                btn_redo: "Redo",
                btn_osd_toggle: "OSD",
            },
        }
    }

    pub const fn localized_title(lang: Language) -> &'static str {
        match lang {
            Language::ZhCn => "AIGO-RS 冰魄 R360 控制台",
            Language::ZhTw => "AIGO-RS 冰魄 R360 控制台",
            Language::EnUs => "AIGO-RS Control Center",
        }
    }
}

impl UiStrings {
    pub fn updates(lang: Language) -> [&'static str; 14] {
        match lang {
            Language::ZhCn => [
                "软件更新",
                "自动检查更新",
                "立即检查",
                "正在检查…",
                "已是最新稳定版",
                "发现新版本",
                "查看发布页",
                "暂时无法检查，请稍后重试",
                "仅手动检查",
                "尚未检查",
                "每天在 GitHub 检查稳定版，不自动下载或安装",
                "上次成功",
                "请求受限，请稍后重试",
                "设置未保存，请检查配置后重试",
            ],
            Language::ZhTw => [
                "軟體更新",
                "自動檢查更新",
                "立即檢查",
                "正在檢查…",
                "已是最新穩定版",
                "發現新版本",
                "檢視發行頁",
                "暫時無法檢查，請稍後重試",
                "僅手動檢查",
                "尚未檢查",
                "每天在 GitHub 檢查穩定版，不自動下載或安裝",
                "上次成功",
                "請求受限，請稍後重試",
                "設定未儲存，請檢查設定後重試",
            ],
            Language::EnUs => [
                "Software updates",
                "Automatic checks",
                "Check now",
                "Checking…",
                "Up to date",
                "New version",
                "View release",
                "Could not check. Try again later.",
                "Manual checks only",
                "Never checked",
                "Checks GitHub daily for stable releases. No automatic downloads or installs.",
                "Last success",
                "Rate limited. Try again later.",
                "Unsaved settings. Check your config and retry.",
            ],
        }
    }
}

impl UiStrings {
    pub fn preferences(lang: Language) -> [&'static str; 15] {
        match lang {
            Language::ZhCn=>["系统与诊断","偏好设置","诊断与资源占用","常规与显示","界面语言","温度单位","采样频率","锁屏自动息屏","开机自启","最小化进托盘","开启","关闭","开机自启时静默进入托盘。左键还原窗口，右键可唤醒、息屏或退出。","立即保存配置","冰魄 R360"],
            Language::ZhTw=>["系統與診斷","偏好設定","診斷與資源使用","一般與顯示","介面語言","溫度單位","取樣頻率","鎖定時關閉螢幕","開機自動啟動","最小化到系統匣","開啟","關閉","開機時自動縮至系統匣。左鍵還原視窗，右鍵可喚醒、關閉螢幕或退出。","立即儲存設定","冰魄 R360"],
            Language::EnUs=>["System","Preferences","Diagnostics","General and display","Language","Temperature","Sampling","Sleep on lock","Start with Windows","Minimize to tray","On","Off","Autostart runs in the tray. Click the icon to restore or right-click for power and exit options.","Save settings","Bingpo R360"]
        }
    }
}

impl UiStrings {
    /// Call only for static UI labels. User strings are rendered as entered.
    pub(crate) fn page(language: Language, label: &'static str) -> &'static str {
        if language == Language::ZhCn {
            return label;
        }
        let (tw,en)=match label{
"冷头总览"=>("冷頭總覽","Overview"),
"实时画面镜像与屏幕快捷控制"=>("實時畫面鏡像與螢幕快捷控制","Live preview and quick controls"),
"默认仪表主题"=>("預設儀表主題","Default dashboard"),
"内置仪表主题"=>("內置儀表主題","Built-in dashboards"),
"Cyber 仪表"=>("Cyber 儀表","Cyber"),
"双环 · 功耗曲线"=>("雙環 · 功耗曲線","Dual gauges"),
"极简圆环"=>("極簡圓環","Minimal"),
"单环 · 温度焦点"=>("單環 · 溫度焦點","Temperature"),
"大字时钟"=>("大字時鐘","Clock"),
"时间 · 简洁摘要"=>("時間 · 簡潔摘要","Time and stats"),
"冷头屏幕调节"=>("冷頭螢幕調節","Display controls"),
"屏幕亮度"=>("螢幕亮度","Brightness"),
"画面旋转"=>("畫面旋轉","Rotation"),
"息屏超时"=>("息屏超時","Timeout"),
"30 秒"=>("30 秒","30 sec"),
"1 分钟"=>("1 分鐘","1 min"),
"2 分钟"=>("2 分鐘","2 min"),
"5 分钟"=>("5 分鐘","5 min"),
"休眠保持显示：开启"=>("休眠保持顯示：開啟","Keep on in sleep · On"),
"休眠保持显示：关闭"=>("休眠保持顯示：關閉","Keep on in sleep · Off"),
"GPU 温度"=>("GPU 溫度","GPU temp"),
"GPU 功耗"=>("GPU 功耗","GPU power"),
"内存"=>("記憶體","Memory"),
"画面裁剪与媒体投放"=>("畫面裁剪與媒體投放","Media & crop"),
"拖拽画面平移 · 滚轮缩放 · 视频自动循环"=>("拖拽畫面平移 · 滾輪縮放 · 影片自動循環","Drag to pan · Scroll to zoom · Video loops"),
"直接按住上方冷头画面拖动位置，滚轮无级缩放"=>("直接按住上方冷頭畫面拖動位置，滾輪無級縮放","Drag the preview to pan. Scroll to zoom."),
"视频 / 动图帧率"=>("影片 / 動圖幀率","Playback rate"),
"导入本地素材"=>("導入本地素材","Import local media"),
"选择图片 / GIF"=>("選擇圖片 / GIF","Image / GIF"),
"选择视频（自动循环）"=>("選擇影片（自動循環）","Loop video"),
"尚未选择图片或视频（支持 PNG/JPG/GIF/MP4/MOV/MKV/WMV）"=>("尚未選擇圖片或影片（支持 PNG/JPG/GIF/MP4/MOV/MKV/WMV）","Select an image or video (PNG/JPG/GIF/MP4/MOV/MKV/WMV)"),
"手动缩放与构图"=>("手動縮放與構圖","Crop and position"),
"重置居中"=>("重置居中","Reset"),
"缩放比例"=>("縮放比例","Zoom"),
"适配模式"=>("適配模式","Fit"),
"铺满 Cover"=>("鋪滿 Cover","Cover"),
"完整 Contain"=>("完整 Contain","Contain"),
"拉伸 Stretch"=>("拉伸 Stretch","Stretch"),
"旋转角度"=>("旋轉角度","Rotation"),
"叠加数据：开启"=>("疊加數據：開啟","Overlay on"),
"叠加数据：关闭"=>("疊加數據：關閉","Overlay off"),
"恢复默认背景"=>("恢復預設背景","Reset background"),
"停止抓屏"=>("停止抓屏","Stop capture"),
"桌面区域捕捉"=>("桌面區域捕捉","Capture desktop"),
"导入的图片、GIF 与视频会自动缓存在此处，点击即投放。"=>("導入的圖片、GIF 與影片會自動緩存在此處，點擊即投放。","Imported files appear here. Click one to display."),
"图片"=>("圖片","Image"),
"视频"=>("影片","Video"),
"删"=>("刪","Del"),
"自由排版工作室"=>("自由排版工作室","Theme studio"),
"文字 / 指标"=>("文字 / 指標","Text / key"),
"量程 min,max"=>("量程 min,max","Range min,max"),
"组件告警"=>("元件告警","Widget alert"),
"动态主题 · 温度告警见系统设置"=>("動態主題 · 溫度告警見系統設定","Dynamic theme · Temperature alerts are in System"),
"选择未锁定的数值组件以设置量程和告警"=>("選擇未鎖定的數值元件以設定量程和告警","Select an unlocked numeric widget for range and alerts"),
"温度告警"=>("溫度告警","Temperature alert"),
"高温 · 顶部警示中"=>("高溫 · 頂部警示中","Hot · Top stripe active"),
"监测中 · 连续 3 次触发"=>("監測中 · 連續 3 次觸發","Monitoring · 3 samples to alert"),
"等待温度数据"=>("等待溫度資料","Waiting for temperature"),
"CPU 或 GPU 持续高温时，在画面顶部显示警示条"=>("CPU 或 GPU 持續高溫時，在畫面頂部顯示警示條","Show a top stripe for sustained CPU or GPU heat"),
"未选中组件"=>("未選中組件","No widget selected"),
"< 上"=>("< 上","< Prev"),
"下 >"=>("下 >","Next >"),
"显示"=>("顯示","Show"),
"隐藏"=>("隱藏","Hide"),
"复制"=>("復制","Copy"),
"删除"=>("刪除","Del"),
"保存主题"=>("儲存主題","Save"),
"失败"=>("失敗","Error"),
"吸附开"=>("吸附開","Snap on"),
"吸附"=>("吸附","Snap"),
"恢复推送"=>("恢復推送","Resume"),
"暂停推送"=>("暫停推送","Pause"),
"解锁"=>("解鎖","Unlock"),
"锁定"=>("鎖定","Lock"),
"切换样式"=>("切換樣式","Style"),
"样式与数据"=>("樣式與數據","Style & data"),
"添加组件"=>("添加組件","Add widget"),
"主题管理"=>("主題管理","Themes"),
"绑定硬件指标"=>("綁定硬體指標","Metric binding"),
"实时时钟"=>("實時時鐘","Clock"),
"固定文字"=>("固定文字","Text"),
"背景卡片框"=>("背景卡片框","Card"),
"请先选中组件"=>("請先選中組件","Select a widget"),
"< 上项"=>("< 上項","< Prev"),
"下项 >"=>("下項 >","Next >"),
"字体与字重"=>("字體與字重","Font & weight"),
"微软雅黑 / Segoe"=>("微軟雅黑 / Segoe","YaHei / Segoe"),
"粗体"=>("粗體","Bold"),
"常规"=>("常規","Regular"),
"文字字号"=>("文字字號","Font size"),
"圆环粗细"=>("圓環粗細","Thickness"),
"不透明度"=>("不透明度","Opacity"),
"进度圆角"=>("進度圓角","Radius"),
"底色透明"=>("底色透明","Fill alpha"),
"样式参数"=>("樣式參數","Style"),
"组件配色"=>("組件配色","Colors"),
"位置微调与尺寸"=>("位置微調與尺寸","Position and size"),
"← 左"=>("← 左","← Left"),
"右 →"=>("右 →","Right →"),
"↑ 上"=>("↑ 上","↑ Up"),
"下 ↓"=>("下 ↓","Down ↓"),
"水平居中"=>("水平居中","Center"),
"上移层"=>("上移層","Raise"),
"下移层"=>("下移層","Lower"),
"宽度 -"=>("寬度 -","W -"),
"宽度 +"=>("寬度 +","W +"),
"高度 -"=>("高度 -","H -"),
"高度 +"=>("高度 +","H +"),
"点击卡片向冷头画布添加新组件"=>("點擊卡片向冷頭畫布添加新組件","Click a card to add a widget"),
"+ 数值指标"=>("+ 數值指標","+ Metric"),
"CPU/GPU 频率、温度、功耗等"=>("CPU/GPU 頻率、溫度、功耗等","Clock, power, temps"),
"+ 圆形仪表"=>("+ 圓形儀表","+ Gauge"),
"带弧形进度与大字数值"=>("帶弧形進度與大字數值","Arc with a value"),
"+ 进度条"=>("+ 進度條","+ Bar"),
"内存 / 显存 / 负载条"=>("記憶體 / 顯存 / 負載條","Load or memory"),
"+ 实时时钟"=>("+ 實時時鐘","+ Clock"),
"HH:MM:SS 大字时间"=>("HH:MM:SS 大字時間","HH:MM:SS"),
"+ 趋势曲线"=>("+ 趨勢曲線","+ Trend"),
"实时负载波动折线"=>("實時負載波動折線","History graph"),
"+ 半透明底板"=>("+ 半透明底板","+ Panel"),
"衬托文字提升视频可读性"=>("襯托文字提升影片可讀性","Text backing"),
"快速切换画布背景"=>("快速切換畫布背景","Change background"),
"图片 / GIF"=>("圖片 / GIF","Image / GIF"),
"视频自动循环"=>("影片自動循環","Loop video"),
"清空全部组件"=>("清空全部組件","Clear widgets"),
"纯黑"=>("純黑","Black"),
"深海蓝"=>("深海藍","Navy"),
"石墨灰"=>("石墨灰","Gray"),
"青暗"=>("青暗","Teal"),
"主题文件管理"=>("主題文件管理","Theme files"),
"打开目录"=>("打開目錄","Folder"),
"保存覆盖"=>("儲存覆蓋","Save"),
"另存新主题"=>("另存新主題","Save as"),
"导出 JSON"=>("導出 JSON","Export JSON"),
"导入 JSON"=>("導入 JSON","Import JSON"),
"暂无已保存主题，点击“另存新主题”即可生成 JSON 文件。"=>("暫無已儲存主題，點擊“另存新主題”即可生成 JSON 文件。","Use Save as to create a JSON file."),
"退出"=>("退出","Exit"),
"热重载"=>("熱重載","Reload"),
"未发现 .mirx 模块（可放入 themes/mirx/ 目录自动识别）"=>("未發現 .mirx 模塊（可放入 themes/mirx/ 目錄自動識別）","Put modules in themes/mirx/ to see them here."),
"已暂停"=>("已暫停","Paused"),
"运行中"=>("運行中","Active"),
"点击加载"=>("點擊加載","Load"),
"硬件监控"=>("硬體監控","Telemetry"),
"实时数据"=>("實時數據","Live data"),
"硬件规格详单"=>("硬體規格詳單","Hardware details"),
"处理器 (CPU)"=>("處理器 (CPU)","Processor"),
"独立显卡 (GPU)"=>("獨立顯示卡 (GPU)","Graphics"),
"驱动 / 显存"=>("驅動 / 顯存","Driver / VRAM"),
"系统内存"=>("系統記憶體","Memory"),
"主板型号"=>("主板型號","Board"),
"BIOS 版本"=>("BIOS 版本","BIOS"),
"操作系统"=>("操作系統","OS"),
"存储设备"=>("存儲設備","Storage"),
"处理器 · CPU"=>("處理器 · CPU","Processor"),
"CPU 占用"=>("CPU 占用","CPU load"),
"CPU 频率"=>("CPU 頻率","CPU clock"),
"CPU 温度*"=>("CPU 溫度*","CPU temp*"),
"CPU 功耗*"=>("CPU 功耗*","CPU power*"),
"显卡 · GPU"=>("顯示卡 · GPU","Graphics"),
"GPU 负载"=>("GPU 負載","GPU load"),
"核心频率"=>("核心頻率","Core clock"),
"显存 / 内存 / 网络"=>("顯存 / 記憶體 / 網絡","Memory and network"),
"显存用量"=>("顯存用量","VRAM"),
"内存占用"=>("記憶體占用","RAM"),
"网络下行"=>("網絡下行","Download"),
"网络上行"=>("網絡上行","Upload"),
"未检测到 CPU 温度源：开启 HWiNFO64 / AIDA64 / MSI Afterburner / LibreHardwareMonitor 共享内存或 Web 服务即可自动读取"=>("未檢測到 CPU 溫度源：開啟 HWiNFO64 / AIDA64 / MSI Afterburner / LibreHardwareMonitor 共享記憶體或 Web 服務即可自動讀取","No CPU temperature. Enable HWiNFO, AIDA64, Afterburner or LibreHardwareMonitor."),
"CPU 占用与后台节能"=>("CPU 占用與后臺節能","CPU and background usage"),
"本程序 CPU"=>("本程序 CPU","App CPU"),
"系统总 CPU"=>("系統總 CPU","System CPU"),
"渲染 / 解码单核负载"=>("渲染 / 解碼單核負載","Render / decode per core"),
"USB 推流单帧耗时"=>("USB 推流單幀耗時","USB frame time"),
"实时内存占用"=>("實時記憶體占用","Memory"),
"4K UI 帧缓冲（托盘释放为 0 MB）"=>("4K UI 幀緩沖（托盤釋放為 0 MB）","UI buffers (released in tray)"),
"中文字体缓存（已去重粗体）"=>("中文字體緩存（已去重粗體）","Font cache"),
"视频解码 + NVML 驱动缓冲"=>("影片解碼 + NVML 驅動緩沖","Decoder + NVML"),
"冷头镜像与协议帧队列"=>("冷頭鏡像與協議幀隊列","Preview and queue"),
"握手探活"=>("握手探活","Probe"),
"启用实时模式"=>("啟用實時模式","Start stream"),
        _=>return label,
        };
        if language == Language::ZhTw {
            tw
        } else {
            en
        }
    }
}

/// Resolve the current language at paint time, even after switching languages.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StudioNotice {
    Busy,
    Removed,
    Saved(String),
    FileError,
    WriteError,
    InvalidEdit,
    ApplyError,
    Loaded(String),
    Running(String),
    ModuleError,
    Reloaded,
    Refreshed,
    ReloadError,
    Json,
}

impl StudioNotice {
    pub(crate) fn label(&self, lang: Language) -> (String, bool) {
        use StudioNotice::*;
        let (cn, tw, en, error) = match self {
            Busy => (
                "主题队列繁忙，请重试",
                "主題佇列忙碌，請重試",
                "Theme queue busy. Try again.",
                true,
            ),
            Removed => (
                "已移至 .removed 备份",
                "已移至 .removed 備份",
                "Moved to .removed backup",
                false,
            ),
            Saved(_) => ("已保存", "已儲存", "Saved", false),
            FileError => (
                "操作失败，请检查文件或版本",
                "操作失敗，請檢查檔案或版本",
                "Check the file and version, then retry.",
                true,
            ),
            WriteError => (
                "当前主题未保存，请检查写入权限",
                "目前主題未儲存，請檢查寫入權限",
                "Theme not saved. Check write access.",
                true,
            ),
            InvalidEdit => (
                "无改动或输入无效",
                "無變更或輸入無效",
                "No changes or invalid input",
                true,
            ),
            ApplyError => (
                "主题应用失败，保留原画面",
                "主題套用失敗，保留原畫面",
                "Could not apply theme. Previous view kept.",
                true,
            ),
            Loaded(_) => ("已加载", "已載入", "Loaded", false),
            Running(_) => ("正在运行", "正在執行", "Running", false),
            ModuleError => (
                ".mirx 加载失败，详见诊断",
                ".mirx 載入失敗，請查看診斷",
                "Module load failed. See diagnostics.",
                true,
            ),
            Reloaded => (
                "已重新加载 .mirx 模块",
                "已重新載入 .mirx 模組",
                "Module reloaded",
                false,
            ),
            Refreshed => (
                "模块列表无变化",
                "模組清單無變更",
                "Module list unchanged",
                false,
            ),
            ReloadError => (
                "重新加载失败，详见诊断",
                "重新載入失敗，請查看診斷",
                "Reload failed. See diagnostics.",
                true,
            ),
            Json => (
                "已切换回 JSON 主题",
                "已切換回 JSON 主題",
                "Switched to JSON theme",
                false,
            ),
        };
        let label = match lang {
            Language::ZhCn => cn,
            Language::ZhTw => tw,
            Language::EnUs => en,
        };
        let msg = match self {
            Saved(name) | Loaded(name) | Running(name) => format!("{label} · {name}"),
            _ => label.into(),
        };
        (msg, error)
    }
}

#[test]
fn studio_notices_keep_severity_across_languages() {
    for lang in [Language::ZhCn, Language::ZhTw, Language::EnUs] {
        assert!(StudioNotice::WriteError.label(lang).1);
        let (name, error) = StudioNotice::Saved("Error 失败.json".into()).label(lang);
        assert!(!error && name.ends_with("Error 失败.json"));
    }
    assert_eq!(
        StudioNotice::Loaded("A".into()).label(Language::EnUs).0,
        "Loaded · A"
    );
}
