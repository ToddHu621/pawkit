//! One directory for the sidebar, settings search, and links from the desk.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RowKind {
    /// 纯行：无箭头、无二级页
    Plain,
    /// 展开行：右侧 ⌄/⌃ 原地展开、无二级页
    InlineExpand,
    /// 进入行：保留兼容（全量收平后当前为 0 项）
    #[allow(dead_code)]
    DetailPage,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum SettingGroup {
    Character,
    Profile,
    PetDisplay,
    Personality,
    Actions,
    BagPosition,
    BagPages,
    Capsule,
    BagAvoidance,
    BagAnimation,
    PawButton,
    DesktopTheme,
    WindowTheme,
    Motion,
    ReminderRouting,
    Messages,
    Mail,
    Devices,
    SystemAlerts,
    OffWork,
    Water,
    Sedentary,
    Focus,
    Lunch,
    Today,
    Care,
    Food,
    Weather,
    Todos,
    Calendar,
    Lyrics,
    Shelf,
    Clipboard,
    Ai,
    StockWatch,
    QuietOverview,
    Startup,
    Fullscreen,
    Troubleshooting,
    NoticeApi,
    About,
    PluginManager,
}

pub(super) struct SettingEntry(
    pub SettingGroup,
    pub &'static str,
    pub &'static [&'static str],
);

impl SettingEntry {
    pub(super) fn matches(&self, query: &str, page_title: &str) -> bool {
        query.split_whitespace().all(|word| {
            std::iter::once(page_title)
                .chain(std::iter::once(self.1))
                .chain(self.2.iter().copied())
                .any(|text| {
                    let name = text.to_lowercase();
                    name.contains(word) || (name.chars().count() >= 2 && word.contains(&name))
                })
        })
    }
}

pub(super) struct SettingPage {
    pub title: &'static str,
    pub groups: &'static [SettingEntry],
}

use SettingGroup::*;

// Keep the first five indices compatible with the existing window and drawer shortcuts.
pub(super) const PAGES: &[SettingPage] = &[
    SettingPage {
        title: "桌宠",
        groups: &[
            SettingEntry(
                Character,
                "角色",
                &[
                    "切换角色",
                    "角色包",
                    "进宝",
                    "橘虎斑",
                    "柴犬",
                    "暹罗",
                    "petpacks",
                    "pet-manifest",
                ],
            ),
            SettingEntry(
                PetDisplay,
                "形态与摆放",
                &[
                    "形态",
                    "模式",
                    "桌宠显示",
                    "办公模式",
                    "键盘和鼠标配色",
                    "键盘配色",
                    "键盘颜色",
                    "键帽",
                    "鼠标配色",
                    "鼠标颜色",
                    "键鼠配色",
                    "允许上窗沿",
                    "打开窗口时自动上窗沿",
                    "窗口移近时自动上窗沿",
                    "猫爪脚印",
                    "窗沿草地花园",
                    "窗沿装饰",
                    "原地陪伴",
                    "自由活动",
                    "作息",
                    "自动散步",
                    "走动",
                    "自己活动",
                    "小窝",
                    "猫窝",
                    "道具",
                    "食碗",
                    "睡觉",
                    "贴边",
                    "探头",
                    "缩放",
                    "大小",
                    "回到右下角",
                    "桌宠置顶",
                    "应用上层",
                ],
            ),
            SettingEntry(
                Personality,
                "性格",
                &["性格", "黏人", "元气", "安静", "活泼"],
            ),
            SettingEntry(
                Actions,
                "互动动作",
                &[
                    "动作点播",
                    "玩球",
                    "走路",
                    "打滚",
                    "洗脸",
                    "伸懒腰",
                    "眨眼",
                    "打哈欠",
                    "吃饭",
                    "顺毛",
                ],
            ),
        ],
    },
    SettingPage {
        title: "健康与专注",
        groups: &[
            SettingEntry(
                Today,
                "今日记录",
                &["今天的记录", "健康记录", "打卡", "饮水统计", "分享图片", "卡片"],
            ),
            SettingEntry(
                Water,
                "喝水提醒",
                &["饮水", "水杯", "毫升", "喝水间隔", "每日目标"],
            ),
            SettingEntry(Sedentary, "久坐提醒", &["起身", "活动", "伸展", "坐多久"]),
            SettingEntry(
                Focus,
                "专注计时",
                &["番茄专注", "番茄钟", "计时器", "休息时长", "免打扰"],
            ),
            SettingEntry(Lunch, "午休时段", &["午休", "午间", "暂停提醒", "免打扰"]),
        ],
    },
    SettingPage {
        title: "爱宠与护理",
        groups: &[
            SettingEntry(
                Profile,
                "爱宠资料",
                &[
                    "养宠记录",
                    "宠物档案",
                    "宠物护理",
                    "昵称",
                    "名字",
                    "生日",
                    "品种",
                    "毛色",
                    "到家",
                    "周年",
                    "年龄",
                    "体重",
                ],
            ),
            SettingEntry(
                Care,
                "护理提醒",
                &[
                    "养宠记录",
                    "宠物护理",
                    "驱虫",
                    "疫苗",
                    "滤芯",
                    "猫砂",
                    "指甲",
                    "备忘",
                    "护理任务",
                ],
            ),
            SettingEntry(
                Food,
                "口粮与补货",
                &["养宠记录", "猫粮", "狗粮", "主粮", "食量", "开袋", "余量"],
            ),
        ],
    },
    SettingPage {
        title: "消息与提醒",
        groups: &[
            SettingEntry(
                ReminderRouting,
                "提醒位置",
                &[
                    "提醒出现的位置",
                    "通知位置",
                    "主动提醒",
                    "提醒方式",
                    "提醒在哪",
                    "提醒入口",
                    "横幅",
                    "待处理提醒",
                ],
            ),
            SettingEntry(
                Messages,
                "聊天消息",
                &[
                    "微信",
                    "企微",
                    "企业微信",
                    "飞书",
                    "钉钉",
                    "qq",
                    "腾讯会议",
                    "闪烁",
                    "托盘",
                    "唤起",
                    "微信快捷键",
                    "显示隐藏",
                ],
            ),
            SettingEntry(
                Devices,
                "无线设备",
                &[
                    "蓝牙",
                    "耳机",
                    "设备电量",
                    "电量不足",
                    "低电量",
                    "连接",
                    "断开",
                    "外设",
                ],
            ),
            SettingEntry(
                SystemAlerts,
                "系统与按键提示",
                &[
                    "键鼠",
                    "充电",
                    "音量",
                    "静音",
                    "大小写",
                    "大写锁定",
                    "NumLock",
                    "数字锁",
                    "输入法",
                    "中英",
                    "麦克风",
                    "摄像头",
                    "隐私",
                    "网络",
                    "断网",
                    "Wi-Fi",
                    "电源",
                    "低电量",
                    "音频输出",
                    "U盘",
                    "移动硬盘",
                    "外接显示器",
                ],
            ),
            SettingEntry(
                Mail,
                "邮箱验证码",
                &[
                    "守护邮箱",
                    "邮件",
                    "imap",
                    "tls",
                    "otp",
                    "授权码",
                    "outlook",
                    "gmail",
                    "163",
                    "自定义服务器",
                ],
            ),
            SettingEntry(OffWork, "下班提醒", &["下班时间", "准点"]),
        ],
    },
    SettingPage {
        title: "百宝袋",
        groups: &[
            SettingEntry(
                BagPosition,
                "位置与展开",
                &[
                    "入口何时显示",
                    "顶部固定",
                    "顶部形态",
                    "形态",
                    "刘海",
                    "刘海态",
                    "胶囊态",
                    "嵌入任务栏",
                    "任务栏",
                    "回到桌宠身边",
                    "回到进宝身边",
                    "自由悬浮",
                    "百宝袋置顶",
                    "应用上层",
                    "鼠标移到胶囊",
                    "悬停展开",
                    "不展开",
                    "胶囊宽度",
                    "面板宽度",
                    "提示",
                    "回位",
                    "自动回位",
                    "贴边",
                ],
            ),
            SettingEntry(
                BagPages,
                "工具清单",
                &[
                    "百宝袋工具",
                    "百宝袋里有哪些工具",
                    "面板内容",
                    "分页",
                    "百宝袋展示分页",
                    "打开时显示",
                    "推荐精简",
                    "全部开启",
                    "小工具箱",
                    "工具箱",
                    "木鱼",
                    "敲木鱼",
                    "每秒收入",
                    "音量混音",
                    "秒表",
                    "便签",
                    "纪念日",
                ],
            ),
            SettingEntry(
                Capsule,
                "百宝袋显示",
                &[
                    "胶囊",
                    "胶囊态",
                    "刘海",
                    "刘海态",
                    "形态",
                    "胶囊里显示什么",
                    "顶部时间",
                    "秒钟",
                    "农历",
                    "年月日",
                    "日期",
                    "无线设备电量",
                    "收起态",
                    "岛上显示",
                    "胶囊信息",
                    "常驻显示",
                    "电量",
                    "电脑电量",
                    "排序",
                ],
            ),
            SettingEntry(
                BagAvoidance,
                "窗口避让",
                &[
                    "被窗口挡住时",
                    "自动避让",
                    "常用浏览器",
                    "顶部胶囊折叠",
                    "遮挡时缩成细条",
                    "自定义应用",
                    "保留胶囊",
                    "免打扰",
                ],
            ),
            SettingEntry(
                BagAnimation,
                "提示与自动回位",
                &["重要日程", "自动回到桌宠旁", "提醒图标", "回位", "高级交互"],
            ),
        ],
    },
    SettingPage {
        title: "音乐与歌词",
        groups: &[SettingEntry(
            Lyrics,
            "音乐与歌词",
            &[
                "lrc",
                "歌词偏移",
                "提前",
                "延后",
                "翻译",
                "顶部音乐栏",
                "歌词时间",
                "联网歌词",
                "本地歌词目录",
            ],
        )],
    },
    SettingPage {
        title: "待办与日程",
        groups: &[
            SettingEntry(
                Todos,
                "待办清单",
                &["任务", "周报", "重复", "工作日", "添加待办"],
            ),
            SettingEntry(
                Calendar,
                "日历与会前提醒",
                &[
                    "会议",
                    "日历订阅",
                    "ics",
                    "日程来源",
                    "会前",
                    "联网日历",
                    "会议提前提醒",
                ],
            ),
        ],
    },
    SettingPage {
        title: "文件与剪贴板",
        groups: &[
            SettingEntry(
                Clipboard,
                "剪贴板历史",
                &["安全剪贴板", "复制", "粘贴", "复制历史", "密码", "图片"],
            ),
            SettingEntry(
                Shelf,
                "置物架",
                &["毛线球", "暂存篮", "文件", "拖放", "暂存"],
            ),
        ],
    },
    SettingPage {
        title: "天气",
        groups: &[SettingEntry(
            Weather,
            "天气",
            &["当地天气", "定位", "双城", "高温", "寒潮", "雷雨", "关窗", "刷新天气"],
        )],
    },
    SettingPage {
        title: "外观",
        groups: &[
            SettingEntry(
                DesktopTheme,
                "桌面主题",
                &[
                    "极夜纯黑",
                    "奶油暖白",
                    "晴雪磨砂",
                    "深空磨砂",
                    "流光幻彩",
                    "初樱柔粉",
                    "液态玻璃",
                    "晨昏自动",
                    "玄墨纯黑",
                    "暖瓷奶霜",
                    "雪雾透璃",
                    "夜幕暗璃",
                    "流彩云境",
                    "绯樱轻雾",
                    "晨昏随行",
                    "毛玻璃",
                    "背景模糊",
                    "透明度",
                    "不透明度",
                    "亮度自适应",
                    "桌面主题",
                    "皮肤",
                    "预览",
                    "刘海",
                    "刘海态",
                    "胶囊态",
                    "形态",
                ],
            ),
            SettingEntry(
                PawButton,
                "猫爪按钮",
                &[
                    "软垫",
                    "配色",
                    "颜色",
                    "鼠尾草",
                    "奶油白",
                    "暖杏",
                    "雾霾蓝",
                    "豆沙粉",
                    "色值",
                    "自定义颜色",
                ],
            ),
            SettingEntry(
                Motion,
                "减少动画",
                &["减少动画", "减弱动效", "减少开合动画", "开合动画", "动效", "晃动"],
            ),
            SettingEntry(
                WindowTheme,
                "设置窗口外观",
                &[
                    "浅色",
                    "深色",
                    "夜间",
                    "跟随系统",
                    "设置配色",
                    "奶油暖光",
                    "暖咖夜色",
                ],
            ),
        ],
    },
    SettingPage {
        title: "AI 用量",
        groups: &[SettingEntry(
            Ai,
            "AI 账号与额度",
            &[
                "额度",
                "AI 额度",
                "AI 会话",
                "会话追踪",
                "回到会话",
                "任务完成提醒",
                "quota",
                "token",
                "codex",
                "claude",
                "deepseek",
                "kimi",
                "智谱",
                "minimax",
                "openrouter",
                "opencode",
                "kiro",
                "Kiro",
                "Antigravity",
                "WorkBuddy",
                "Cursor",
                "中转站",
                "newapi",
                "oneapi",
                "sub2api",
                "api 密钥",
            ],
        )],
    },
    SettingPage {
        title: "通用设置",
        groups: &[
            SettingEntry(
                QuietOverview,
                "免打扰总览",
                &["免打扰", "安静", "防打扰", "避让", "午休", "全屏"],
            ),
            SettingEntry(Startup, "开机启动", &["开机", "自启", "启动"]),
            SettingEntry(
                Fullscreen,
                "全屏时隐藏",
                &["全屏", "游戏", "演示", "隐身", "免打扰", "免打扰总览"],
            ),
            SettingEntry(
                Troubleshooting,
                "显示问题与数据",
                &[
                    "渲染",
                    "兼容",
                    "direct3d",
                    "d3d12",
                    "opengl",
                    "黑框",
                    "透明",
                    "目录",
                    "日志",
                    "诊断",
                    "数据目录",
                ],
            ),
            SettingEntry(
                NoticeApi,
                "本机通知接口",
                &["本地通知", "脚本", "接口", "API", "TCP"],
            ),
            SettingEntry(
                About,
                "版本与更新",
                &[
                    "关于",
                    "版本",
                    "版本号",
                    "更新",
                    "检查更新",
                    "自动更新",
                    "升级",
                    "新版本",
                    "版本与恢复",
                    "快捷键",
                    "手势",
                    "重置",
                    "恢复默认",
                    "小兜",
                    "pawkit",
                ],
            ),
        ],
    },
    SettingPage {
        title: "插件与扩展",
        groups: &[SettingEntry(
            PluginManager,
            "插件管理",
            &[
                "插件",
                "扩展",
                "plugin",
                "外部插件",
                "脚本",
                "插件目录",
                "主题包",
                "pawtheme",
                "小工具箱",
                "工具箱",
                "木鱼",
                "敲木鱼",
                "每秒收入",
                "音量混音",
                "秒表",
                "便签",
                "纪念日",
            ],
        )],
    },
    SettingPage {
        title: "今日行情",
        groups: &[SettingEntry(
            StockWatch,
            "今日行情",
            &[
                "今日行情",
                "股市行情",
                "自选行情",
                "股票",
                "自选",
                "指数",
                "日 K",
                "行情",
                "kline",
                "stock",
            ],
        )],
    },
];

pub(super) struct Category {
    pub title: &'static str,
    pub description: &'static str,
    pub legacy_page: usize,
    pub sections: &'static [(&'static str, &'static [SettingGroup])],
}

pub(super) const CATEGORIES: &[Category] = &[
    Category {
        title: "桌宠",
        description: "角色、摆放、互动动作与养宠记录都在这一页直接调整；点「⌄」原地展开。",
        legacy_page: 0,
        sections: &[
            ("", &[Character, PetDisplay, Personality, Actions]),
            ("养宠记录", &[Care, Food]),
        ],
    },
    Category {
        title: "百宝袋",
        description: "调整百宝袋停靠与窗口避让，并直接管理百宝袋内的全部工具开关与顺序。",
        legacy_page: 4,
        sections: &[
            ("显示与避让", &[BagPosition, BagAvoidance]),
            ("工具清单", &[BagPages]),
        ],
    },
    Category {
        title: "提醒与专注",
        description: "直接切换开关，点「⌄」原地调整时间、间隔与提醒位置，无需跳页。",
        legacy_page: 1,
        sections: &[
            ("日常节奏", &[Water, Sedentary, Focus, OffWork]),
            ("免打扰与提醒位置", &[Fullscreen, Lunch, ReminderRouting]),
        ],
    },
    Category {
        title: "常用工具",
        description: "音乐、天气、日历、待办、剪贴板、置物架、今日行情与 AI 额度都在这一页直接展开管理。",
        legacy_page: 5,
        sections: &[(
            "",
            &[Lyrics, Weather, Calendar, Todos, Clipboard, Shelf, StockWatch, Ai],
        )],
    },
    Category {
        title: "消息与设备",
        description: "聊天消息、邮箱验证码、无线设备与系统按键提示都在这一页原地展开管理。",
        legacy_page: 3,
        sections: &[("", &[Messages, Mail, Devices, SystemAlerts])],
    },
    Category {
        title: "概览与外观",
        description: "桌面主题、实时预览、猫爪配色、百宝袋显示与高频开关都在这一页直接调整。",
        legacy_page: 9,
        sections: &[
            ("百宝袋显示", &[Capsule]),
            ("窗口与动效", &[WindowTheme, Motion]),
        ],
    },
    Category {
        title: "通用与扩展",
        description: "开机启动、显示排查、本机数据与版本恢复归在「通用」；外部插件与本机通知接口归在「扩展与开发者」。",
        legacy_page: 11,
        sections: &[
            ("通用", &[Startup, Troubleshooting, About]),
            ("扩展与开发者", &[PluginManager, NoticeApi]),
        ],
    },
];

pub(super) fn page_for(group: SettingGroup) -> usize {
    PAGES
        .iter()
        .position(|page| page.groups.iter().any(|entry| entry.0 == group))
        .expect("every settings destination is registered")
}

pub(super) fn entry_for(group: SettingGroup) -> &'static SettingEntry {
    PAGES[page_for(group)]
        .groups
        .iter()
        .find(|entry| entry.0 == group)
        .expect("every settings destination is registered")
}

pub(super) fn category_for(page: usize, group: Option<SettingGroup>) -> usize {
    if let Some(group) = group {
        match group {
            Profile => return 0,
            BagAnimation => return 1,
            Today | QuietOverview => return 2,
            DesktopTheme | PawButton => return 5,
            _ => {}
        }
        return CATEGORIES
            .iter()
            .position(|category| {
                category
                    .sections
                    .iter()
                    .any(|(_, groups)| groups.contains(&group))
            })
            .expect("every settings destination has a category");
    }
    match page {
        0 | 2 => 0,
        4 => 1,
        1 => 2,
        5..=8 | 10 | 13 => 3,
        3 => 4,
        9 => 5,
        _ => 6,
    }
}

pub(super) fn search_settings(query: &str) -> Vec<SettingGroup> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return Vec::new();
    }
    let mut results = Vec::new();
    for (page_idx, page) in PAGES.iter().enumerate() {
        for entry in page.groups {
            let group = entry.0;
            let category_index = category_for(page_idx, Some(group));
            let category = &CATEGORIES[category_index];
            let score = if entry.1.to_lowercase() == query {
                0
            } else if entry.2.iter().any(|alias| alias.to_lowercase() == query) {
                1
            } else if entry.1.to_lowercase().contains(&query) {
                2
            } else if entry.matches(&query, "") {
                3
            } else if [category.title, page.title]
                .iter()
                .any(|title| title.to_lowercase().contains(&query))
            {
                4
            } else {
                continue;
            };
            results.push((score, category_index, group));
        }
    }
    results.sort_by_key(|&(score, category, _)| (score, category));
    let matched: std::collections::HashSet<SettingGroup> =
        results.iter().map(|&(_, _, group)| group).collect();
    results
        .into_iter()
        .filter(|&(_, _, group)| {
            let host = group.canonical_host();
            host == group || !matched.contains(&host)
        })
        .map(|(_, _, group)| group)
        .collect()
}

#[allow(dead_code)]
pub(super) const DETAIL_PAGE_COUNT: usize = SettingGroup::DETAIL_PAGE_COUNT;

impl SettingGroup {
    #[allow(dead_code)]
    pub(super) const DETAIL_PAGE_COUNT: usize = 0;

    pub(super) fn row_kind(self) -> RowKind {
        match self {
            Personality | Fullscreen | Today | Clipboard | WindowTheme | Motion | PawButton
            | Startup | QuietOverview | DesktopTheme | BagPages => RowKind::Plain,
            Character | PetDisplay | Actions | BagPosition | Capsule
            | BagAvoidance | BagAnimation | ReminderRouting | Messages | Mail
            | Devices | SystemAlerts | OffWork | Water | Sedentary | Focus | Lunch | Profile
            | Care | Food | Weather | Todos | Calendar | Lyrics | Shelf | Ai | StockWatch
            | Troubleshooting | NoticeApi | About | PluginManager => RowKind::InlineExpand,
        }
    }

    pub(super) fn canonical_host(self) -> SettingGroup {
        match self {
            BagAnimation => BagPosition,
            QuietOverview => Fullscreen,
            other => other,
        }
    }

    #[allow(dead_code)]
    pub(super) fn all_detail_groups() -> Vec<SettingGroup> {
        PAGES
            .iter()
            .flat_map(|page| page.groups.iter().map(|entry| entry.0))
            .filter(|group| group.row_kind() == RowKind::DetailPage)
            .collect()
    }

    pub(super) fn bag_tab(self) -> Option<crate::config::PawTab> {
        use crate::config::PawTab;
        Some(match self {
            Lyrics => PawTab::Music,
            Todos => PawTab::Todo,
            Water => PawTab::Water,
            Focus => PawTab::Focus,
            Sedentary => PawTab::Sedentary,
            Weather => PawTab::Weather,
            Calendar => PawTab::Calendar,
            Shelf => PawTab::Shelf,
            Clipboard => PawTab::Clipboard,
            Mail => PawTab::Mail,
            Ai => PawTab::AiQuota,
            Care => PawTab::Care,
            Devices => PawTab::Wireless,
            StockWatch => PawTab::Stock,
            _ => return None,
        })
    }
}

pub(super) fn setting_group_for_tab(tab: crate::config::PawTab) -> Option<SettingGroup> {
    PAGES
        .iter()
        .flat_map(|page| page.groups.iter().map(|entry| entry.0))
        .find(|group| group.bag_tab() == Some(tab))
}
