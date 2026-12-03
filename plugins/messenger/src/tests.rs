//! 通讯软件守护单元测试：覆盖 Windows 合成窗口/托盘/热键验证与跨平台元数据/策略测试。

#[cfg(windows)]
use crate::hotkey::{parse_wechat_hotkey, WeChatHotkey};
#[cfg(windows)]
use crate::model::{
    normalized_path, publisher_allowed_for, MessengerClient, OpenError, TrackedTarget, UnreadItem,
};
#[cfg(windows)]
use crate::qq_toasts;
#[cfg(windows)]
use crate::service::MessengerFlashService;
#[cfg(windows)]
use crate::win::*;
#[cfg(windows)]
use pawkit_core::runtime::MESSENGER_OPEN;
#[cfg(windows)]
use std::collections::HashMap;
#[cfg(windows)]
use std::sync::{mpsc, Arc, Mutex};
#[cfg(windows)]
use std::time::{Duration, Instant};
#[cfg(windows)]
use windows::core::w;
#[cfg(windows)]
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
#[cfg(windows)]
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
#[cfg(windows)]
use windows::Win32::System::Threading::GetCurrentProcess;
#[cfg(windows)]
use windows::Win32::UI::WindowsAndMessaging::*;

// 并行单元测试共享同一个测试宿主进程 PID，串行化顶层合成 HWND 测试避免跨线程 EnumWindows 互相干扰
#[cfg(windows)]
static WIN_TEST_LOCK: Mutex<()> = Mutex::new(());

#[cfg(windows)]
unsafe extern "system" fn dummy_wndproc(
    h: HWND,
    m: u32,
    w: WPARAM,
    l: LPARAM,
) -> LRESULT {
    DefWindowProcW(h, m, w, l)
}

#[cfg(windows)]
fn run_open_for_test(unread: UnreadItem, paths: &[String]) -> Result<(), OpenError> {
    let started = process_started(unsafe { GetCurrentProcess() }).unwrap();
    let target = (unread.pid != 0).then_some(TrackedTarget { unread, started });
    OpenRequest {
        unread,
        target,
        allow_tray: true,
        wechat_hotkey: None,
    }
    .run_with_paths(paths)
    .map(|_| ())
}

#[cfg(windows)]
#[test]
fn wechatappex_and_spoofed_publishers_are_strictly_rejected() {
    assert!(publisher_allowed_for(
        MessengerClient::WeChat,
        "Weixin.exe",
        "Tencent Technology (Shenzhen) Company Limited"
    ));
    assert!(publisher_allowed_for(
        MessengerClient::WeChat,
        "WeChat.exe",
        "Tencent"
    ));
    assert!(
        !publisher_allowed_for(MessengerClient::WeChat, "WeChatAppEx.exe", "Tencent"),
        "绝不能把小程序/渲染辅助进程 WeChatAppEx.exe 识别为微信主窗口"
    );
    assert!(publisher_allowed_for(
        MessengerClient::Feishu,
        "Feishu.exe",
        "Beijing Feishu Technology Co., Ltd."
    ));
    assert!(publisher_allowed_for(
        MessengerClient::DingTalk,
        "DingTalk.exe",
        "Alibaba Group."
    ));
    assert!(!publisher_allowed_for(
        MessengerClient::Feishu,
        "Feishu.exe",
        "Tencent"
    ));
    assert!(!publisher_allowed_for(
        MessengerClient::DingTalk,
        "DingTalk.exe",
        "Unknown"
    ));
}

#[cfg(windows)]
#[test]
fn clicking_wechat_alert_never_shows_hidden_qt_frame_or_helper_window() {
    let _lock = WIN_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    unsafe {
        let inst = GetModuleHandleW(None).unwrap().into();
        let qt_cls = w!("Qt51514QWindowIcon");
        let _ = RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(dummy_wndproc),
            hInstance: inst,
            lpszClassName: qt_cls,
            ..Default::default()
        });
        // 复现微信 4.x 缩入系统托盘时的隐藏 Qt 主窗口（带 WS_OVERLAPPEDWINDOW，但未显示）：
        // 旧实现直接对其调用 ShowWindow(SW_SHOW) 会导致微信白屏死锁！
        let hidden_qt = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            qt_cls,
            w!("Peeko synthetic WeChat4"),
            WS_OVERLAPPEDWINDOW,
            0,
            0,
            820,
            620,
            None,
            None,
            inst,
            None,
        )
        .unwrap();
        let hidden_helper = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            w!("STATIC"),
            w!(""),
            WS_POPUP,
            0,
            0,
            10,
            10,
            None,
            None,
            inst,
            None,
        )
        .unwrap();

        let paths = [normalized_path(
            &std::env::current_exe().unwrap().to_string_lossy(),
        )];
        let pid = std::process::id();

        let res_qt = run_open_for_test(
            UnreadItem {
                client: MessengerClient::WeChat,
                pid,
                window: hidden_qt.0 as isize,
            },
            &paths,
        );
        let qt_visible = IsWindowVisible(hidden_qt).as_bool();

        let res_helper = run_open_for_test(
            UnreadItem {
                client: MessengerClient::WeChat,
                pid,
                window: hidden_helper.0 as isize,
            },
            &paths,
        );
        let helper_visible = IsWindowVisible(hidden_helper).as_bool();

        let _ = DestroyWindow(hidden_qt);
        let _ = DestroyWindow(hidden_helper);

        assert!(
            !qt_visible && res_qt.is_err(),
            "点击查看绝不能把缩在托盘的隐藏微信 Qt 主框架强行 SW_SHOW 出来导致白屏卡死"
        );
        assert!(
            !helper_visible && res_helper.is_err(),
            "点击查看绝不能把隐藏辅助窗口显示出来"
        );
    }
}

#[cfg(windows)]
#[test]
fn qq_and_office_clients_never_show_hidden_helpers_or_ambiguous_frames() {
    let _lock = WIN_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    unsafe {
        let inst = GetModuleHandleW(None).unwrap().into();
        let paths = [normalized_path(
            &std::env::current_exe().unwrap().to_string_lossy(),
        )];
        let pid = std::process::id();
        let helper = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            w!("STATIC"),
            w!(""),
            WS_POPUP,
            -10000,
            -10000,
            400,
            500,
            None,
            None,
            inst,
            None,
        )
        .unwrap();

        for client in [
            MessengerClient::WeCom,
            MessengerClient::Feishu,
            MessengerClient::DingTalk,
            MessengerClient::Qq,
        ] {
            let res = run_open_for_test(
                UnreadItem {
                    client,
                    pid,
                    window: helper.0 as isize,
                },
                &paths,
            );
            assert!(res.is_err(), "{} 辅助窗必须被拒绝唤起", client.name());
            assert!(!IsWindowVisible(helper).as_bool());
        }
        let _ = DestroyWindow(helper);

        // 验证办公软件同进程多窗口歧义拒绝与归属弹窗解析
        let started = process_started(GetCurrentProcess()).unwrap();
        for (client, cls) in [
            (MessengerClient::WeCom, w!("WeWorkWindow")),
            (MessengerClient::Feishu, w!("Chrome_WidgetWin_1")),
            (MessengerClient::DingTalk, w!("StandardFrame_DingTalk")),
        ] {
            let _ = RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(dummy_wndproc),
                hInstance: inst,
                lpszClassName: cls,
                ..Default::default()
            });
            let first = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                cls,
                w!("Peeko office test"),
                WS_OVERLAPPEDWINDOW,
                -10000,
                -10000,
                420,
                520,
                None,
                None,
                inst,
                None,
            )
            .unwrap();
            let target = TrackedTarget {
                unread: UnreadItem {
                    client,
                    pid,
                    window: first.0 as isize,
                },
                started,
            };
            assert!(office_ready_with_paths(target, &paths));

            let owned_popup = CreateWindowExW(
                WS_EX_TOOLWINDOW,
                w!("STATIC"),
                w!(""),
                WS_POPUP,
                -10000,
                -10000,
                200,
                120,
                first,
                None,
                inst,
                None,
            )
            .unwrap();
            assert_eq!(
                office_flash_target(client, owned_popup, &paths),
                Some(target.unread),
                "属于唯一主窗口的子弹窗应自动归属到主窗口"
            );
            let _ = DestroyWindow(owned_popup);

            let second = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                cls,
                w!("Peeko office test 2"),
                WS_OVERLAPPEDWINDOW,
                -10000,
                -10000,
                420,
                520,
                None,
                None,
                inst,
                None,
            )
            .unwrap();
            assert!(
                !office_ready_with_paths(target, &paths),
                "同进程出现多个主窗口后不得盲猜唤起"
            );
            let _ = DestroyWindow(first);
            let _ = DestroyWindow(second);
        }
    }
}

#[cfg(windows)]
#[test]
fn messenger_open_lane_caps_to_single_concurrent_worker() {
    let (rel_tx, rel_rx) = mpsc::channel();
    let (rdy_tx, rdy_rx) = mpsc::channel();
    let lease = MESSENGER_OPEN.acquire().unwrap();
    let worker = lease
        .spawn(move || {
            rdy_tx.send(()).unwrap();
            let _ = rel_rx.recv();
        })
        .unwrap();
    rdy_rx.recv_timeout(Duration::from_secs(2)).unwrap();

    for client in MessengerClient::ALL {
        let res = OpenRequest {
            unread: UnreadItem::unidentified(client),
            target: None,
            allow_tray: true,
            wechat_hotkey: None,
        }
        .start(|| {});
        assert_eq!(res.unwrap_err(), OpenError::Busy);
    }

    rel_tx.send(()).unwrap();
    worker.join().unwrap();
    assert_eq!(MESSENGER_OPEN.active(), 0);
}

#[cfg(windows)]
#[test]
fn multi_account_tray_exclusion_and_burst_rearm_behave_accurately() {
    let r1 = RECT {
        left: 100,
        top: 1000,
        right: 124,
        bottom: 1024,
    };
    let r2 = RECT {
        left: 130,
        top: 1000,
        right: 154,
        bottom: 1024,
    };
    assert_eq!(remaining_tray_button(&[r1, r2], &[Some(r1)]), Some(1));
    assert_eq!(remaining_tray_button(&[r1, r2], &[None]), None);
    // A single verified account may use its unique named button without icon coordinates.
    assert_eq!(remaining_tray_button(&[r1], &[]), Some(0));
    assert_eq!(remaining_tray_button(&[r1, r2], &[]), None);
    assert!(wechat_tray_name("微信\n新消息"));
    assert!(wechat_tray_name("Weixin（新消息）"));
    assert!(wechat_tray_name("WeChat: new messages"));
    assert!(!wechat_tray_name("微信输入法"));
    assert!(!wechat_tray_name("微信开发者工具"));
    assert!(!wechat_tray_name("WeChat DevTools"));

    let mut st = SharedHookState::default();
    let t0 = Instant::now();
    let item = UnreadItem {
        client: MessengerClient::WeChat,
        pid: 4242,
        window: 0x1001,
    };
    assert!(st.record_flash(item, t0));
    assert!(!st.record_flash(item, t0 + Duration::from_secs(1)));
    st.clear_account(MessengerClient::WeChat, 4242);
    assert!(
        st.record_flash(item, t0 + Duration::from_secs(2)),
        "用户查看账号并清除后，再次收起的新消息不得被 5 秒合并窗口吞掉"
    );
}

#[cfg(windows)]
#[test]
fn wechat4_sibling_pids_tray_classes_and_single_owner_fallback_work_safely() {
    // 1. 微信 4.x 同账号兄弟进程：8024(主/托盘) 与 45540(闪动窗) 同在 explorer(18572) 下
    let mut single_parents = HashMap::new();
    single_parents.insert(8024, 18572);
    single_parents.insert(45540, 18572);
    assert_eq!(account_tray_pid(45540, &[8024], &single_parents), Some(8024));

    // 即使父进程已退出导致进程树断链，唯一托盘宿主也可安全匹配
    let mut orphan_parents = HashMap::new();
    orphan_parents.insert(8024, 18572);
    orphan_parents.insert(45540, 99999);
    assert_eq!(account_tray_pid(45540, &[8024], &orphan_parents), Some(8024));

    // 2. 多开场景：同在 explorer(18572) 下有两个独立微信账号时，同级进程绝不跨账号乱猜
    let mut dual_parents = HashMap::new();
    dual_parents.insert(100, 18572);
    dual_parents.insert(101, 100);
    dual_parents.insert(102, 100);
    dual_parents.insert(200, 18572);
    dual_parents.insert(201, 200);
    dual_parents.insert(300, 18572);
    assert_eq!(
        account_tray_pid(102, &[101, 201], &dual_parents),
        Some(101),
        "同一微信根进程 100 下的兄弟进程 102 应精确归属到同树托盘宿主 101"
    );
    assert_eq!(
        account_tray_pid(300, &[101, 201], &dual_parents),
        None,
        "explorer 下存在两个独立微信账号时，不得猜测归属"
    );
    assert_eq!(
        account_tray_pid(18572, &[101, 201], &dual_parents),
        None
    );

    // 3. 托盘窗口类名识别：覆盖微信 4.x / Qt 托盘类，排除普通主窗口与辅助窗
    assert!(is_wechat_tray_class("WxTrayIconMessageWindowClass"));
    assert!(is_wechat_tray_class("WeixinTrayIconWindow"));
    assert!(is_wechat_tray_class("WeChatTrayWnd"));
    assert!(is_wechat_tray_class("Qt51514TrayWindow"));
    assert!(!is_wechat_tray_class("WeChatMainWndForPC"));
    assert!(!is_wechat_tray_class("Qt51514QWindowIcon"));
    assert!(!is_wechat_tray_class("STATIC"));
    assert!(!is_wechat_tray_class("Chrome_WidgetWin_0"));

    // 4. QQ / 办公客户端同账号进程家族识别不跨越 explorer
    assert_eq!(
        same_client_family_pids(102, &[100, 101, 102, 200, 201], &dual_parents),
        vec![102, 100, 101]
    );
    assert_eq!(
        same_client_family_pids(201, &[100, 101, 102, 200, 201], &dual_parents),
        vec![201, 200]
    );
}

#[cfg(windows)]
#[test]
fn dingtalk_9x_distinguishes_qt_main_window_from_hidden_dialogs_and_small_frames() {
    let _lock = WIN_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    unsafe {
        let inst = GetModuleHandleW(None).unwrap().into();
        for cls in [w!("StandardFrame_DingTalk"), w!("Qt51511QWindowIcon")] {
            let _ = RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(dummy_wndproc),
                hInstance: inst,
                lpszClassName: cls,
                ..Default::default()
            });
        }
        let paths = [normalized_path(
            &std::env::current_exe().unwrap().to_string_lossy(),
        )];
        let pid = std::process::id();
        let started = process_started(GetCurrentProcess()).unwrap();

        // 1. 钉钉 9.x（StandardFrame_DingTalk 主窗 + 3 个隐藏 Qt 对话框）：最小化或隐藏到托盘都能精准归属
        for (state, frame_style) in [("最小化", 0x260f_0000u32), ("隐藏到托盘", 0x060f_0000)] {
            let main = CreateWindowExW(
                WINDOW_EX_STYLE(0x100),
                w!("StandardFrame_DingTalk"),
                w!("Pawkit synthetic DingTalk"),
                WINDOW_STYLE(frame_style),
                -10000,
                -10000,
                1200,
                800,
                None,
                None,
                inst,
                None,
            )
            .unwrap();
            let dialogs = [0; 3].map(|_| {
                CreateWindowExW(
                    WINDOW_EX_STYLE(0x100),
                    w!("Qt51511QWindowIcon"),
                    w!(""),
                    WINDOW_STYLE(0x86cf_0000),
                    -10000,
                    -10000,
                    655,
                    517,
                    None,
                    None,
                    inst,
                    None,
                )
                .unwrap()
            });
            let original = TrackedTarget {
                unread: UnreadItem {
                    client: MessengerClient::DingTalk,
                    pid,
                    window: main.0 as isize,
                },
                started,
            };
            assert!(
                dialogs
                    .iter()
                    .all(|d| !office_main_window(*d, MessengerClient::DingTalk)),
                "{state}：存在 StandardFrame 主窗口时隐藏 Qt 对话框不得算作主窗口"
            );
            assert!(office_ready_with_paths(original, &paths));
            assert_eq!(
                office_flash_target(MessengerClient::DingTalk, main, &paths),
                Some(original.unread)
            );
            assert_eq!(
                office_flash_target(MessengerClient::DingTalk, dialogs[0], &paths),
                Some(UnreadItem::unidentified(MessengerClient::DingTalk))
            );
            let _ = DestroyWindow(main);
            for dialog in dialogs {
                let _ = DestroyWindow(dialog);
            }
        }

        // 2. 钉钉 9.x 无 StandardFrame：无标题栏 Qt 主窗口 + 3 个带标题栏的隐藏 Qt 对话框
        for (state, main_style) in [
            ("显示", 0x960f_0000u32),
            ("最小化", 0xb60f_0000),
            ("隐藏到托盘", 0x860f_0000),
        ] {
            assert!(dingtalk_frameless_main_style(main_style));
            assert!(!dingtalk_frameless_main_style(0x86cf_0000));
            let main = CreateWindowExW(
                WINDOW_EX_STYLE(0x100),
                w!("Qt51511QWindowIcon"),
                w!("Pawkit synthetic DingTalk Qt"),
                WINDOW_STYLE(main_style),
                -10000,
                -10000,
                1200,
                800,
                None,
                None,
                inst,
                None,
            )
            .unwrap();
            let dialogs = [0; 3].map(|_| {
                CreateWindowExW(
                    WINDOW_EX_STYLE(0x100),
                    w!("Qt51511QWindowIcon"),
                    w!(""),
                    WINDOW_STYLE(0x86cf_0000),
                    -10000,
                    -10000,
                    655,
                    517,
                    None,
                    None,
                    inst,
                    None,
                )
                .unwrap()
            });
            let original = TrackedTarget {
                unread: UnreadItem {
                    client: MessengerClient::DingTalk,
                    pid,
                    window: main.0 as isize,
                },
                started,
            };
            assert_eq!(
                office_flash_target(MessengerClient::DingTalk, main, &paths),
                Some(original.unread),
                "{state}：无标题栏 Qt 主窗口闪动必须唯一对应自身"
            );
            assert!(office_ready_with_paths(original, &paths));
            assert_eq!(
                office_flash_target(MessengerClient::DingTalk, dialogs[0], &paths),
                Some(UnreadItem::unidentified(MessengerClient::DingTalk)),
                "{state}：无归属关系的隐藏 Qt 对话框不得借用主窗口"
            );
            let diag = describe_process_windows(MessengerClient::DingTalk, pid);
            assert!(
                diag.contains("Qt51511QWindowIcon")
                    && diag.contains("655×517")
                    && !diag.contains("Pawkit synthetic"),
                "{state}：诊断日志应仅记类名和尺寸，绝不记录标题：{diag}"
            );
            let _ = DestroyWindow(main);
            for dialog in dialogs {
                let _ = DestroyWindow(dialog);
            }
        }

        // 3. 两个同样式 Qt 主窗口并存时绝不猜测归属
        for style in [0x16cf_0000u32, 0x860f_0000] {
            let pair = [0; 2].map(|_| {
                CreateWindowExW(
                    WINDOW_EX_STYLE(0x100),
                    w!("Qt51511QWindowIcon"),
                    w!(""),
                    WINDOW_STYLE(style),
                    -10000,
                    -10000,
                    1200,
                    800,
                    None,
                    None,
                    inst,
                    None,
                )
                .unwrap()
            });
            assert_eq!(
                office_flash_target(MessengerClient::DingTalk, pair[0], &paths),
                Some(UnreadItem::unidentified(MessengerClient::DingTalk))
            );
            for window in pair {
                let _ = DestroyWindow(window);
            }
        }

        // 4. 最小化的 220×220 小 StandardFrame 凭恢复尺寸排除，不遮挡真实 Qt 主窗口；原主窗口重建需同进程且可信
        let small = CreateWindowExW(
            WINDOW_EX_STYLE(0x100),
            w!("StandardFrame_DingTalk"),
            w!(""),
            WINDOW_STYLE(0x060f_0000),
            -10000,
            -10000,
            220,
            220,
            None,
            None,
            inst,
            None,
        )
        .unwrap();
        let qt = CreateWindowExW(
            WINDOW_EX_STYLE(0x100),
            w!("Qt51511QWindowIcon"),
            w!(""),
            WINDOW_STYLE(0x860f_0000),
            -10000,
            -10000,
            1200,
            800,
            None,
            None,
            inst,
            None,
        )
        .unwrap();
        let _ = ShowWindow(small, SW_SHOWMINNOACTIVE);
        assert!(IsIconic(small).as_bool());
        assert!(!office_main_window(small, MessengerClient::DingTalk));
        let original = TrackedTarget {
            unread: UnreadItem {
                client: MessengerClient::DingTalk,
                pid,
                window: qt.0 as isize,
            },
            started,
        };
        assert_eq!(
            office_flash_target(MessengerClient::DingTalk, qt, &paths),
            Some(original.unread)
        );
        assert!(office_ready_with_paths(original, &paths));

        let new_main = CreateWindowExW(
            WINDOW_EX_STYLE(0x100),
            w!("Qt51511QWindowIcon"),
            w!(""),
            WINDOW_STYLE(0x860f_0000),
            -10000,
            -10000,
            1200,
            800,
            None,
            None,
            inst,
            None,
        )
        .unwrap();
        assert_eq!(
            rebuild_office_target(original, &paths),
            None,
            "原窗口存活时禁止重绑"
        );
        let _ = DestroyWindow(qt);
        let rebuilt = TrackedTarget {
            unread: UnreadItem {
                window: new_main.0 as isize,
                ..original.unread
            },
            ..original
        };
        assert_eq!(rebuild_office_target(original, &paths), Some(rebuilt));
        assert_eq!(
            rebuild_office_target(
                TrackedTarget {
                    started: started.wrapping_add(1),
                    ..original
                },
                &paths
            ),
            None,
            "禁止重绑到复用 PID 的新进程"
        );
        let _ = DestroyWindow(small);
        let _ = DestroyWindow(new_main);
    }
}

#[cfg(windows)]
#[test]
fn feishu_standalone_windows_attribute_to_main_and_tray_uses_relaunch() {
    // 1. 唤起路径：飞书隐藏在托盘时绝不强行 SW_SHOW，改为单实例 Relaunch；最小化在任务栏照常 Restore
    assert_eq!(
        office_wake_route(MessengerClient::Feishu, false, false),
        OfficeWakeRoute::Relaunch
    );
    assert_eq!(
        office_wake_route(MessengerClient::Feishu, false, true),
        OfficeWakeRoute::Relaunch
    );
    assert_eq!(
        office_wake_route(MessengerClient::Feishu, true, true),
        OfficeWakeRoute::Restore
    );
    assert_eq!(
        office_wake_route(MessengerClient::Feishu, true, false),
        OfficeWakeRoute::Focus
    );
    assert_eq!(
        office_wake_route(MessengerClient::DingTalk, false, false),
        OfficeWakeRoute::Show
    );
    assert_eq!(
        office_wake_route(MessengerClient::WeCom, true, true),
        OfficeWakeRoute::Restore
    );

    // 2. 办公客户端恢复晚于前台事件时，定时轮询必须复查前台以清除飞书提醒
    let pending = [
        UnreadItem {
            client: MessengerClient::Feishu,
            pid: 21,
            window: 42,
        },
        UnreadItem::unidentified(MessengerClient::DingTalk),
        UnreadItem {
            client: MessengerClient::WeChat,
            pid: 22,
            window: 43,
        },
    ];
    assert_eq!(
        foreground_check_clients(&pending, true, false),
        vec![
            MessengerClient::Feishu,
            MessengerClient::DingTalk,
            MessengerClient::WeChat
        ]
    );
    assert!(foreground_check_clients(&pending, false, false).is_empty());
    assert_eq!(
        foreground_check_clients(&pending, false, true),
        vec![MessengerClient::Feishu]
    );

    // 3. 飞书独立会话/文档窗口归属与最小化恢复尺寸判定
    let _lock = WIN_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    unsafe {
        let inst = GetModuleHandleW(None).unwrap().into();
        let _ = RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(dummy_wndproc),
            hInstance: inst,
            lpszClassName: w!("Chrome_WidgetWin_1"),
            ..Default::default()
        });
        let paths = [normalized_path(
            &std::env::current_exe().unwrap().to_string_lossy(),
        )];
        let pid = std::process::id();
        let started = process_started(GetCurrentProcess()).unwrap();

        for (state, main_style) in [("显示", 0x16cf_0000u32), ("隐藏到托盘", 0x06cf_0000)] {
            let make = |title, style| {
                CreateWindowExW(
                    WINDOW_EX_STYLE(0x0020_0100),
                    w!("Chrome_WidgetWin_1"),
                    title,
                    WINDOW_STYLE(style),
                    -10000,
                    -10000,
                    1200,
                    800,
                    None,
                    None,
                    inst,
                    None,
                )
                .unwrap()
            };
            let main = make(w!("飞书"), main_style);
            let chat = make(w!("项目讨论独立窗口"), 0x16cf_0000);
            let original = TrackedTarget {
                unread: UnreadItem {
                    client: MessengerClient::Feishu,
                    pid,
                    window: main.0 as isize,
                },
                started,
            };
            assert!(
                !office_main_window(chat, MessengerClient::Feishu),
                "{state}：飞书独立会话窗口不得被当成第二个冲突主窗口"
            );
            assert!(office_ready_with_paths(original, &paths));
            assert_eq!(
                office_flash_target(MessengerClient::Feishu, main, &paths),
                Some(original.unread)
            );
            assert_eq!(
                office_flash_target(MessengerClient::Feishu, chat, &paths),
                Some(original.unread),
                "{state}：独立会话窗口闪动应归属到同进程飞书主窗口"
            );

            // 同进程再出现第二个应用名主窗口时不得盲猜
            let lookalike = make(w!("Feishu"), 0x16cf_0000);
            assert_eq!(
                office_flash_target(MessengerClient::Feishu, chat, &paths),
                Some(UnreadItem::unidentified(MessengerClient::Feishu))
            );
            let _ = DestroyWindow(lookalike);
            let _ = DestroyWindow(main);
            assert!(
                office_main_window(chat, MessengerClient::Feishu),
                "{state}：找不到主窗口时沿用通用规则"
            );
            let _ = DestroyWindow(chat);
        }

        // 最小化后的同名小窗（220×220）凭 GetWindowPlacement 恢复尺寸排除，不影响主窗口与独立会话归属
        let make_sized = |title, w_px, h_px| {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("Chrome_WidgetWin_1"),
                title,
                WS_OVERLAPPEDWINDOW,
                -10000,
                -10000,
                w_px,
                h_px,
                None,
                None,
                inst,
                None,
            )
            .unwrap()
        };
        let main = make_sized(w!("飞书"), 998, 726);
        let small = make_sized(w!("Feishu"), 220, 220);
        let chat = make_sized(w!("独立会话"), 400, 500);
        for window in [main, small] {
            let _ = ShowWindow(window, SW_SHOWMINNOACTIVE);
            assert!(IsIconic(window).as_bool());
        }
        let original = TrackedTarget {
            unread: UnreadItem {
                client: MessengerClient::Feishu,
                pid,
                window: main.0 as isize,
            },
            started,
        };
        assert!(
            !office_main_window(small, MessengerClient::Feishu),
            "220×220 小窗最小化后必须凭恢复尺寸排除"
        );
        assert!(office_ready_with_paths(original, &paths));
        assert_eq!(
            office_flash_target(MessengerClient::Feishu, main, &paths),
            Some(original.unread)
        );
        assert_eq!(
            office_flash_target(MessengerClient::Feishu, chat, &paths),
            Some(original.unread),
            "同名小窗不得干扰独立会话归属"
        );
        assert_eq!(
            office_flash_target(MessengerClient::Feishu, small, &paths),
            Some(UnreadItem::unidentified(MessengerClient::Feishu)),
            "同名小窗自身闪动不得借用主窗口"
        );
        for window in [chat, small, main] {
            let _ = DestroyWindow(window);
        }
    }
}

#[cfg(windows)]
#[test]
fn wechat_hotkey_sendinput_abi_sequence_and_visibility_guard_are_safe() {
    #[cfg(target_pointer_width = "64")]
    assert_eq!(std::mem::size_of::<RawInput>(), 40);
    #[cfg(target_pointer_width = "32")]
    assert_eq!(std::mem::size_of::<RawInput>(), 28);

    // 校验组合键按下与逆序抬起顺序
    assert_eq!(
        hotkey_sequence(WeChatHotkey::default_ctrl_alt_w()),
        vec![
            (VK_CONTROL, false),
            (VK_MENU, false),
            (b'W' as u16, false),
            (b'W' as u16, true),
            (VK_MENU, true),
            (VK_CONTROL, true),
        ]
    );
    let win_alt_f1 = parse_wechat_hotkey("Win+Alt+F1").unwrap();
    assert_eq!(
        hotkey_sequence(win_alt_f1),
        vec![
            (VK_MENU, false),
            (VK_LWIN, false),
            (0x70, false),
            (0x70, true),
            (VK_LWIN, true),
            (VK_MENU, true),
        ]
    );

    // 校验可见性守卫：隐藏 Qt 窗返回 None（可走热键），可见 Qt 窗返回 Some（严禁发送切换热键防误隐藏）
    let _lock = WIN_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    unsafe {
        let inst = GetModuleHandleW(None).unwrap().into();
        let qt_cls = w!("Qt51514QWindowIcon");
        let _ = RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(dummy_wndproc),
            hInstance: inst,
            lpszClassName: qt_cls,
            ..Default::default()
        });
        let paths = [normalized_path(
            &std::env::current_exe().unwrap().to_string_lossy(),
        )];

        let hidden_qt = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            qt_cls,
            w!("Pawkit hidden WeChat"),
            WS_OVERLAPPEDWINDOW,
            -10000,
            -10000,
            820,
            620,
            None,
            None,
            inst,
            None,
        )
        .unwrap();
        assert_eq!(
            any_visible_wechat_main_window(&paths),
            None,
            "隐藏的微信主窗不应触发可见性拦截"
        );

        let visible_qt = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            qt_cls,
            w!("Pawkit visible WeChat"),
            WINDOW_STYLE(WS_OVERLAPPEDWINDOW.0 | WS_VISIBLE.0),
            -10000,
            -10000,
            820,
            620,
            None,
            None,
            inst,
            None,
        )
        .unwrap();
        assert_eq!(
            any_visible_wechat_main_window(&paths),
            Some(visible_qt),
            "已有可见微信主窗时必须检出并拦截切换热键，防止误隐藏"
        );

        let _ = DestroyWindow(visible_qt);
        let _ = DestroyWindow(hidden_qt);
    }
}

#[cfg(windows)]
#[test]
fn qq_flash_deduplicates_unidentified_tray_and_main_pids_with_upgrade() {
    let mut st = SharedHookState::default();
    let t0 = Instant::now();
    let same_family = |a: u32, b: u32| a == b || a == 0 || b == 0 || (a == 100 && b == 200) || (a == 200 && b == 100);

    // 1. 未识别 QQ toast (pid=0) 入队
    let toast_unknown = UnreadItem::unidentified(MessengerClient::Qq);
    assert!(st.record_flash_with(toast_unknown, t0, same_family));
    assert_eq!(st.incoming, vec![toast_unknown]);

    // 2. 托盘宿主 (pid=100, window=111) 紧随到达 -> 原地升级，不重复压入第二条 QQ
    let tray_qq = UnreadItem { client: MessengerClient::Qq, pid: 100, window: 111 };
    let _ = st.record_flash_with(tray_qq, t0 + Duration::from_millis(200), same_family);
    assert_eq!(st.incoming.len(), 1);
    assert_eq!(st.incoming[0], tray_qq);

    // 3. 主窗口闪烁 (pid=200, window=222) 到达 -> 同一 QQ 实例原地更新为最新目标，始终只有 1 条
    let main_qq = UnreadItem { client: MessengerClient::Qq, pid: 200, window: 222 };
    let _ = st.record_flash_with(main_qq, t0 + Duration::from_millis(400), same_family);
    assert_eq!(st.incoming.len(), 1);
    assert_eq!(st.incoming[0], main_qq);

    // 4. 之后再收到未识别 toast (pid=0) -> 绝不用 pid=0 降级覆盖已识别目标，且不增加条目
    let _ = st.record_flash_with(toast_unknown, t0 + Duration::from_secs(6), same_family);
    assert_eq!(st.incoming.len(), 1);
    assert_eq!(st.incoming[0], main_qq);

    // 5. 不同微信/QQ 客户端互不干扰
    let wechat = UnreadItem { client: MessengerClient::WeChat, pid: 300, window: 333 };
    assert!(st.record_flash_with(wechat, t0 + Duration::from_secs(6), same_family));
    assert_eq!(st.incoming.len(), 2);
}

#[cfg(windows)]
#[test]
fn shared_hook_state_prunes_stale_bursts_and_caps_count() {
    let mut st = SharedHookState::default();
    let t0 = Instant::now();
    for pid in 1..=80u32 {
        let item = UnreadItem {
            client: MessengerClient::WeChat,
            pid,
            window: pid as isize,
        };
        assert!(st.record_flash_with(item, t0 + Duration::from_millis(pid as u64), |a, b| a == b));
    }
    assert!(st.bursts.len() <= 64);
    st.prune_stale_bursts(t0 + Duration::from_secs(120));
    assert!(st.bursts.is_empty());
}

#[cfg(windows)]
#[test]
fn ignore_unread_clears_unread_and_keeps_burst_guard() {
    let shared = Arc::new(Mutex::new(SharedHookState::default()));
    let mut svc = MessengerFlashService {
        qq_toasts: qq_toasts::Watcher::start(false, shared.clone(), || {}),
        shared: shared.clone(),
        stop_tx: None,
        thread_id: None,
        targets: HashMap::new(),
        processes: HashMap::new(),
        unreads: Vec::new(),
        preview_until: None,
        opening: None,
        opening_confirm: None,
        last_prune: Instant::now(),
    };

    // 1. 预览态未读可被 ignore_unread 干净清除
    svc.preview();
    let preview_item = UnreadItem::unidentified(MessengerClient::WeChat);
    assert_eq!(svc.presented_unreads(), &[preview_item]);
    assert!(svc.ignore_unread(Some(preview_item)));
    assert!(svc.presented_unreads().is_empty());

    // 2. 真实未读忽略后从 unreads/incoming 清除，但保留 burst 守卫拦截 5 秒内残余闪烁
    let wechat = UnreadItem {
        client: MessengerClient::WeChat,
        pid: 5150,
        window: 0x2048,
    };
    let qq = UnreadItem {
        client: MessengerClient::Qq,
        pid: 6160,
        window: 0x3096,
    };
    svc.unreads.push(wechat);
    svc.unreads.push(qq);
    {
        let mut st = shared.lock().unwrap();
        let t0 = Instant::now();
        assert!(st.record_flash(wechat, t0));
    }

    assert!(svc.ignore_unread(Some(wechat)));
    assert_eq!(svc.unreads(), &[qq], "忽略微信不应影响其他客户端未读");

    let mut st = shared.lock().unwrap();
    assert!(
        st.incoming.iter().all(|u| u.client != MessengerClient::WeChat),
        "被忽略账号的待消费 incoming 闪烁应一并清空"
    );
    let guard = st
        .bursts
        .get(&(MessengerClient::WeChat, 5150))
        .expect("忽略未读后必须保留 burst 守卫");
    let guarded_at = guard.last.expect("burst 守卫时间戳应已刷新");
    assert_eq!(guard.window, 0x2048);

    assert!(
        !st.record_flash(wechat, guarded_at + Duration::from_secs(1)),
        "5 秒合并窗口内的残余 HSHELL_FLASH 脉冲不得立即复弹已忽略提醒"
    );
    assert!(
        st.record_flash(wechat, guarded_at + Duration::from_secs(6)),
        "超过 5 秒合并窗口后的真正新消息必须正常触发提醒"
    );
}

mod meta_tests {
    use crate::hotkey::{
        execute_hidden_wechat_wake, parse_wechat_hotkey, plan_wechat_wake, WeChatHotkey,
        WeChatWakePlan,
    };
    use crate::model::{plugin_meta, OpenError};

    #[test]
    fn plugin_meta_matches_messenger_descriptor() {
        let meta = plugin_meta();
        assert_eq!(meta.id, "messenger");
        assert_eq!(meta.name, "聊天消息守护");
        assert_eq!(meta.version, env!("CARGO_PKG_VERSION"));
        assert_eq!(meta.author, "Pawkit");
        assert_eq!(meta.category, pawkit_core::PluginCategory::SystemGuard);
        assert_eq!(meta.origin, pawkit_core::PluginOrigin::Builtin);
        assert!(meta.default_enabled);
        assert!(!meta.has_panel && !meta.has_capsule && meta.has_settings);
        assert!(meta.keywords.iter().any(|k| k == "messenger"));
        assert!(meta.keywords.iter().any(|k| k == "微信"));
    }

    #[test]
    fn wechat_hotkey_parser_and_formatter_handle_valid_and_invalid_chords() {
        // 默认 Ctrl+Alt+W
        let def = WeChatHotkey::default_ctrl_alt_w();
        assert_eq!(
            def,
            WeChatHotkey {
                ctrl: true,
                alt: true,
                shift: false,
                win: false,
                vk: b'W' as u16,
            }
        );
        assert_eq!(def.format(), "Ctrl+Alt+W");
        assert_eq!(parse_wechat_hotkey("Ctrl+Alt+W"), Some(def));
        assert_eq!(parse_wechat_hotkey("ctrl+alt+w"), Some(def));
        assert_eq!(parse_wechat_hotkey("  Control + Menu + w  "), Some(def));

        // 常见合法组合与 roundtrip
        for (input, canonical) in [
            ("Ctrl+Alt+W", "Ctrl+Alt+W"),
            ("Alt+Shift+Q", "Alt+Shift+Q"),
            ("alt+shift+q", "Alt+Shift+Q"),
            ("Ctrl+Shift+F1", "Ctrl+Shift+F1"),
            ("ctrl+shift+f12", "Ctrl+Shift+F12"),
            ("Win+Alt+W", "Win+Alt+W"),
            ("super+alt+0", "Win+Alt+0"),
            ("Ctrl+9", "Ctrl+9"),
            ("Shift+A", "Shift+A"),
            ("Win+Ctrl+Alt+Shift+F6", "Win+Ctrl+Alt+Shift+F6"),
        ] {
            let parsed = parse_wechat_hotkey(input)
                .unwrap_or_else(|| panic!("应成功解析合法快捷键 {input}"));
            let formatted = parsed.format();
            assert_eq!(formatted, canonical);
            assert_eq!(
                parse_wechat_hotkey(&formatted),
                Some(parsed),
                "格式化后应可无损回解析：{formatted}"
            );
        }

        // 检查 F1 / F12 的虚拟键码
        assert_eq!(parse_wechat_hotkey("Ctrl+F1").unwrap().vk, 0x70);
        assert_eq!(parse_wechat_hotkey("Ctrl+F12").unwrap().vk, 0x7B);

        // 非法或空串必须拒绝
        for invalid in [
            "",
            "   ",
            "W",
            "0",
            "F1",
            "Ctrl",
            "Ctrl+Alt",
            "Ctrl+Alt+",
            "+Ctrl+W",
            "Ctrl++W",
            "Ctrl+Ctrl+W",
            "Ctrl+W+Q",
            "Ctrl+F0",
            "Ctrl+F13",
            "Ctrl+F01",
            "Ctrl+Space",
            "Ctrl+Escape",
            "Ctrl+微信",
        ] {
            assert_eq!(
                parse_wechat_hotkey(invalid),
                None,
                "非法快捷键字符串必须返回 None：{invalid:?}"
            );
        }
    }

    #[test]
    fn wechat_wake_plan_guards_visible_window_and_falls_back_cleanly() {
        let hk = WeChatHotkey::default_ctrl_alt_w();

        // Tier 1: 可见/最小化微信主窗存在时，无论是否配置热键或允许托盘，都只走恢复路径，绝不发切换热键
        for (hotkey, allow_tray) in [
            (Some(hk), true),
            (Some(hk), false),
            (None, true),
            (None, false),
        ] {
            assert_eq!(
                plan_wechat_wake(true, hotkey, allow_tray),
                WeChatWakePlan::RestoreExisting
            );
        }

        // Tier 2 / Tier 3 决策：微信隐藏在托盘时优先热键 + 自动回退
        assert_eq!(
            plan_wechat_wake(false, Some(hk), true),
            WeChatWakePlan::HotkeyThenFallback {
                hotkey: hk,
                tray_fallback: true,
            }
        );
        assert_eq!(
            plan_wechat_wake(false, Some(hk), false),
            WeChatWakePlan::HotkeyThenFallback {
                hotkey: hk,
                tray_fallback: false,
            }
        );
        assert_eq!(plan_wechat_wake(false, None, true), WeChatWakePlan::TrayOnly);
        assert_eq!(
            plan_wechat_wake(false, None, false),
            WeChatWakePlan::Unavailable
        );

        // 1. 热键成功唤起：直接返回 Ok(()) 且完全不触发托盘回退
        let mut tray_called = false;
        let res = execute_hidden_wechat_wake(
            Some(hk),
            true,
            |used| {
                assert_eq!(used, hk);
                true
            },
            || {
                tray_called = true;
                Ok(())
            },
        );
        assert_eq!(res, Ok(()));
        assert!(!tray_called, "热键成功唤起微信后绝不能再去点击托盘");

        // 2. 热键 280ms 未唤起且允许托盘：无缝自动静默回退到托盘路径
        let mut hotkey_called = false;
        let mut tray_called = false;
        let res = execute_hidden_wechat_wake(
            Some(hk),
            true,
            |_| {
                hotkey_called = true;
                false
            },
            || {
                tray_called = true;
                Ok(())
            },
        );
        assert_eq!(res, Ok(()));
        assert!(hotkey_called && tray_called);

        // 3. 热键未唤起且禁止托盘：不点击托盘并返回原提示错误
        let mut tray_called = false;
        let res = execute_hidden_wechat_wake(
            Some(hk),
            false,
            |_| false,
            || {
                tray_called = true;
                Ok(())
            },
        );
        assert_eq!(
            res,
            Err(OpenError::Failed("请从任务栏或托盘打开微信".into()))
        );
        assert!(!tray_called);

        // 4. 未配置热键 + 允许托盘：跳过热键直达托盘
        let mut hotkey_called = false;
        let mut tray_called = false;
        let res = execute_hidden_wechat_wake(
            None,
            true,
            |_| {
                hotkey_called = true;
                true
            },
            || {
                tray_called = true;
                Ok(())
            },
        );
        assert_eq!(res, Ok(()));
        assert!(!hotkey_called && tray_called);
    }
}
