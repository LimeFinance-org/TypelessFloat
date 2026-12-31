# TypelessFloat

[English](./README.md) | **简体中文**

轻量级 Windows 桌面悬浮按钮，为 **Typeless** 提供不抢焦点的点击式语音控制与多模式快速切换。零第三方依赖，仅依赖系统自带的 `.NET Framework 4.x` 即可一键编译为单文件可执行程序。

## 核心特性

- **不抢占输入框焦点**：基于 `WS_EX_NOACTIVATE` + `UpdateLayeredWindow` 透明分层窗口实现，点击悬浮球时键盘光标保持留在原输入窗口中，且透明边缘自动点击穿透。
- **三种模式右键一键切换**（自动从 `%AppData%\Typeless.exe\app-settings.json` 同步快捷键）：
  - **听写模式**（`dictationMode`，默认 `Ctrl + Alt`）：青柠绿图标
  - **翻译模式**（`translationMode`，默认 `右 Alt + 右 Shift`）：天蓝色图标 + `译` 角标
  - **询问任何问题**（`askAnythingMode`，默认 `右 Alt + Space`）：紫罗兰图标 + `问` 角标
- **麦克风状态闭环同步**：读取 Windows 麦克风隐私状态注册表实时确认 Typeless 是否真正开始/结束录音，支持超时自动重试一次、外部快捷键停止同步及 10 分钟防忘关自动停止。
- **右侧扩展修饰键精准模拟**：通过 `MapVirtualKey(..., MAPVK_VK_TO_VSC_EX)` 正确附带 `KEYEVENTF_EXTENDEDKEY`，准确触发 `RightAlt` / `RightCtrl` 及 `RightAlt + Space` 等组合键。
- **右键实用工具**：
  - 重新读取 Typeless 快捷键
  - **跳过新手配置**：一键关闭 Typeless、备份并将本地 `app-onboarding.json` 标记为已完成，然后自动重启 Typeless，适合切换新账号时免重复走引导页。
- **多屏高 DPI 与记忆状态**：支持 `PerMonitorV2` 缩放、自由拖动贴边限位，自动保存悬浮位置与当前模式至 `%AppData%\TypelessFloat\`。

## 使用方法

### 方式一：直接下载运行
前往本仓库右侧的 **[Releases](../../releases)** 页面下载最新版 `TypelessFloat.exe`，双击运行即可：
- **左键单击**：开始 / 结束当前模式的语音输入（录音时图标平滑放大）
- **左键拖动**：自由调整悬浮球位置
- **右键单击**：切换听写 / 翻译 / 询问模式、重载快捷键、跳过新手配置或退出

### 方式二：从源码自行编译
无需安装 Visual Studio，在 Windows 10/11 上直接运行根目录的构建脚本即可（调用系统自带 `.NET Framework 4.x` 的 `csc.exe`）：

```bat
build.bat
```

编译完成后会在当前目录生成单文件 `TypelessFloat.exe`。

## 项目结构

```text
├── build.bat            # .NET Framework 4.x 一键单文件编译脚本
├── src/
│   ├── FloatButton.cs   # 核心实现（悬浮窗、快捷键同步、状态机、三模式图标渲染、跳过引导）
│   └── app.manifest     # PerMonitorV2 DPI 感知与权限清单
└── assets/
    ├── button.png       # 悬浮按钮底图（内嵌编译为资源）
    └── app.ico          # 应用图标
```

## 注意事项

- 需先安装并运行 Windows 版 **Typeless**，且快捷键需为“单击开始 / 再按结束”的切换方式（不支持硬件 `Fn` 键）。
- 默认以普通用户权限（`asInvoker`）运行；如果当前前台窗口或 Typeless 以管理员权限运行，Windows UIPI 会拦截模拟按键。
