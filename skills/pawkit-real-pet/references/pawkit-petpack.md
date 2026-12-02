# 宠物包格式与 Release 验收

默认在当前小兜 · Pawkit 仓库根目录操作。先确认目标项目的 `Cargo.toml` 和实际加载器。当前 Pawkit 的角色清单、贴边、办公与关键点由 `crates/pawkit-pet/src/{petpack,jb6_book,office,landmarks}.rs` 读取，场景和交互分别核对 `apps/desktop/src/ui/office/`、`apps/desktop/src/ui/stage_view/` 与角色状态机。

| 资源 | 当前约定 |
| --- | --- |
| `pet-manifest.json` | `format_version: 1`，新角色使用独立 `id`。填写作者、描述、`profile`，以及包内 `keys_dir`、`props_file`、`landmarks_file` 等相对路径。日期和体重按用户提供的数据填写。纯关键帧包可使用空 `motion_file`。 |
| `keys/` | 每帧 256×256 透明 PNG，`<动作名>-00.png` 起连续编号。当前固定剪辑每个最多读 64 帧，缺号会截掉后续画格。必需动作是 `frontsit`、`sleep`、`walk`、`settle`、`stretch`、`groom`、`crouch`、`play`、`roll` 和 `eat`。从加载器的清单确认可选过渡名，完整角色按所需链路提供起停、睡醒、吃喝与玩耍过渡。 |
| `actions/` | `03-walk-right.gif` 只提供帧时，帧数必须和 `keys/walk-*.png` 相同。这组 PNG 才是走路画格。通用 `<动作名>.gif` 可能覆盖同名剪辑。演示 GIF 和实际运行素材分开存放。 |
| `props.png`、`water_bowl.png` | 场景图集按 2×2 分格，前三格依次是窝、饭碗、玩具。有用格需有 alpha 大于等于 180 的像素。水碗可单独提供。 |
| `landmarks.json` | 用下方的当前格式标定脸、眼、嘴和步态。模板或识别结果只作起点。 |
| 独立贴边与办公素材 | 探头 PNG 和可选的 `.eyes.json` 均放在 `keys_dir` 内，见[贴边指南](edge-mode.md)。专属办公用 `office_file` 引用包内清单，见[办公指南](office-mode.md)。 |

`profile` 提供 `name`、`breed`、`birthday`、`home_date`、`weight_kg` 和 `personality` 六项。性格可用 `Gentle`、`Clingy`、`Aloof` 或 `Playful`。日期未知可用空字符串，体重未知可用 0，沿用橘虎斑包的做法。

## 关键点和步态参数

下面是一个结构示例。实际数值从交付角色的画格测量。

```json
{
  "clips": {
    "frontsit": [
      { "face": [142, 154], "eyes": [[133, 142], [151, 148]] }
    ]
  },
  "walk_stride_stage_px": 146.09375,
  "bowl_contacts": {
    "eat": { "mouth": [204, 220], "frames": [3, 4, 5] },
    "drink": { "mouth": [204, 224], "frames": [6, 8] }
  }
}
```

- `clips` 以剪辑名映射到关键点序列，`face` 是画布中的二元坐标，`eyes` 按屏幕从左到右给两个中心点。闭眼等无法可靠定位的画格可用空 `eyes`。固定一项可贯穿整个剪辑，逐帧标注则与实际播放的帧序对齐。
- 碗接触的 `frames` 是从零开始的实际接触帧序号。按支撑爪标定 `walk_stride_stage_px`，这是整个素材循环的舞台位移，当前读取范围为 12 到 400。
- 左向镜像通常由运行时生成。定制左右衔接时使用状态机实际调用的剪辑名，例如 `sit-to-stand-leftward` 与 `stop-left-to-sit`。随意新增 `*-left.png` 帧序不会让状态机自动切换。

## 导出与预检

在新目录准备最终动作 PNG、道具和清单。可从 Pawkit 项目根目录复用导出器的素材拷贝步骤。

```powershell
python tooling/art/export_petpack.py --assets "./staging/milo-assets" --out "./staging/milo.petpack" --id milo --name 米洛 --breed 短毛猫 --eye-mode amber
```

该导出器会清空目标的 `keys/` 并重复制，因此使用新输出目录。旧版生成顶层 `frames`，脸和眼带半径，当前 Rust 加载器读取上面的 `clips` 二元坐标，两者不能直接互换。以按剪辑标定的文件替换生成的关键点，核对导出器填入的档案占位值，再补复制 `water_bowl.png` 和需要的 `actions/`。保留源稿，检查结果干净后再制作分发压缩包。

发布的角色关键帧可以是 WebP。下面的整包预检按 PNG 制作源检查。窗沿的 PNG/WebP 和同目录脸部标注用[窗沿与百宝袋互动](window-and-bag.md)中的专用预检，角色在程序里的实际显示仍需按场景验收。

用本技能的 [check_petpack.py](../scripts/check_petpack.py) 做只读检查，需要 Python 3.9 或更新版和 Pillow。填入实际包路径和角色确认过的步态帧数。交付独立探头图时加 `--edge`，需要眨眼时再加 `--edge-blink`，要求两张探头图各自带有效标注。

```powershell
python "<技能目录>/scripts/check_petpack.py" "./staging/milo.petpack" --walk-frames 12 --edge --edge-blink
```

内置角色亦可只预检素材目录和图条。在 Pawkit 根目录执行：

```powershell
python "<技能目录>/scripts/check_petpack.py" --edge-dir resources/keys --edge-blink --office-strip resources/office-poses/jinbao-office-bow-strip.png --office-nap-strip resources/office-poses/jinbao-office-nap-strip.png
```

脚本检查清单、动作 PNG、帧编号、帧时与关键点，也检查已声明的办公清单、俯首图条、爪部裁框、指定的进宝式 12 格趴睡图条和眼位是否符合裁切边界。形变、遮挡、视觉重影、角色切换与点击感受用真实渲染复核。

## 接入验收

- 只需要素材时把输出留在独立目录。接入时，从设置里的「打开角色目录」进入用户角色包目录，也可放到程序旁的 `petpacks`。然后点「重新扫描」，在「当前角色」里选中新包。需要隔离试装时，按 `crates/pawkit-core/src/fs_util.rs` 中 `config_dir()` 当前读取的环境变量指定独立数据目录，保护已有档案和记录。
- 对 Pawkit 统一使用项目发布脚本。在 Pawkit 仓库根目录运行 `powershell -NoProfile -ExecutionPolicy Bypass -File .\tooling\build\package.ps1`。启动当次生成的 `dist/releases/v<版本>-<提交号>[-dirty]/Pawkit-v<版本>-windows-x64/pawkit.exe`，核对进程路径和本次编译产物与便携版的 SHA-256。交付安装包时核对同目录的 `SHA256SUMS.txt`。需覆盖运行中的发行目录时，先让对应实例从托盘正常退出。若打包报文件占用，确认该进程和文件锁已释放，再用同一入口重试。单独交付角色包时可使用用户已有的兼容 Release。
- 确认程序实际用了目标包及专属素材。按任务跑[日常动作](motion-validation.md)、[窗沿与追拍](window-and-bag.md)、[办公模式](office-mode.md)和[贴边模式](edge-mode.md)相应链路，确认暂时找不到资源时回退可用。交付 ZIP 时从新目录解压复测。切回原角色，复核档案、位置和其他角色的素材。
- 可参考 `installed_petpacks_refresh_and_only_the_latest_load_can_switch_the_cat`、`mid_walk_braking_arrival_and_observing_interrupts_are_seamless` 等测试。当前动作预览工具在 `tooling/art/export_action_videos.rs`，复用其采样时明确目标包及输出目录。标明静态检查、合成样片、运行时自动测试、实际发布程序操作各自通过哪些项目。
