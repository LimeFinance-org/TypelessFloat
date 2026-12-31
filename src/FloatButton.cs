using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.Drawing.Imaging;
using System.Globalization;
using System.IO;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Text;
using System.Text.RegularExpressions;
using System.Threading;
using System.Windows.Forms;
using Microsoft.Win32;

namespace TypelessFloat
{
    internal static class Native
    {
        public const int WS_EX_NOACTIVATE = 0x08000000;
        public const int WS_EX_TOOLWINDOW = 0x00000080;
        public const int WS_EX_LAYERED = 0x00080000;

        public const int WM_NCHITTEST = 0x0084;
        public const int WM_MOUSEACTIVATE = 0x0021;
        public const int WM_DPICHANGED = 0x02E0;
        public const int WM_ENDSESSION = 0x0016;
        public const int WM_QUERYENDSESSION = 0x0011;

        public const int HTTRANSPARENT = -1;
        public const int HTCLIENT = 1;
        public const int MA_NOACTIVATE = 3;

        public const int SWP_NOSIZE = 0x0001;
        public const int SWP_NOMOVE = 0x0002;
        public const int SWP_NOZORDER = 0x0004;
        public const int SWP_NOACTIVATE = 0x0010;
        public const int SWP_SHOWWINDOW = 0x0040;

        public const int ULW_ALPHA = 0x00000002;
        public const byte AC_SRC_OVER = 0x00;
        public const byte AC_SRC_ALPHA = 0x01;

        public static readonly IntPtr HWND_TOPMOST = new IntPtr(-1);

        [StructLayout(LayoutKind.Sequential)]
        public struct POINT
        {
            public int X;
            public int Y;
            public POINT(int x, int y) { X = x; Y = y; }
        }

        [StructLayout(LayoutKind.Sequential)]
        public struct SIZE
        {
            public int cx;
            public int cy;
            public SIZE(int x, int y) { cx = x; cy = y; }
        }

        [StructLayout(LayoutKind.Sequential, Pack = 1)]
        public struct BLENDFUNCTION
        {
            public byte BlendOp;
            public byte BlendFlags;
            public byte SourceConstantAlpha;
            public byte AlphaFormat;
        }

        [StructLayout(LayoutKind.Sequential)]
        public struct RECT
        {
            public int Left;
            public int Top;
            public int Right;
            public int Bottom;
        }

        [StructLayout(LayoutKind.Sequential)]
        public struct KEYBDINPUT
        {
            public ushort wVk;
            public ushort wScan;
            public uint dwFlags;
            public uint time;
            public IntPtr dwExtraInfo;
        }

        [StructLayout(LayoutKind.Sequential)]
        public struct MOUSEINPUT
        {
            public int dx;
            public int dy;
            public uint mouseData;
            public uint dwFlags;
            public uint time;
            public IntPtr dwExtraInfo;
        }

        [StructLayout(LayoutKind.Sequential)]
        public struct HARDWAREINPUT
        {
            public uint uMsg;
            public ushort wParamL;
            public ushort wParamH;
        }

        [StructLayout(LayoutKind.Explicit)]
        public struct INPUTUNION
        {
            [FieldOffset(0)] public KEYBDINPUT ki;
            [FieldOffset(0)] public MOUSEINPUT mi;
            [FieldOffset(0)] public HARDWAREINPUT hi;
        }

        [StructLayout(LayoutKind.Sequential)]
        public struct INPUT
        {
            public uint type;
            public INPUTUNION u;
        }

        [DllImport("user32.dll", SetLastError = true)]
        public static extern uint SendInput(uint nInputs, INPUT[] pInputs, int cbSize);

        [DllImport("user32.dll")]
        public static extern uint MapVirtualKey(uint uCode, uint uMapType);

        [DllImport("user32.dll")]
        public static extern short GetAsyncKeyState(int vKey);

        [DllImport("user32.dll")]
        public static extern IntPtr GetForegroundWindow();

        [DllImport("user32.dll")]
        [return: MarshalAs(UnmanagedType.Bool)]
        public static extern bool SetForegroundWindow(IntPtr hWnd);

        [DllImport("user32.dll", SetLastError = true)]
        [return: MarshalAs(UnmanagedType.Bool)]
        public static extern bool SetWindowPos(IntPtr hWnd, IntPtr hWndInsertAfter, int x, int y, int cx, int cy, int flags);

        [DllImport("user32.dll")]
        public static extern IntPtr GetDC(IntPtr hWnd);

        [DllImport("user32.dll")]
        public static extern int ReleaseDC(IntPtr hWnd, IntPtr hDC);

        [DllImport("user32.dll", SetLastError = true)]
        [return: MarshalAs(UnmanagedType.Bool)]
        public static extern bool UpdateLayeredWindow(
            IntPtr hwnd, IntPtr hdcDst, ref POINT pptDst, ref SIZE psize,
            IntPtr hdcSrc, ref POINT pptSrc, int crKey, ref BLENDFUNCTION pblend, int dwFlags);

        [DllImport("user32.dll")]
        public static extern uint GetDpiForWindow(IntPtr hwnd);

        [DllImport("user32.dll")]
        public static extern uint GetDpiForSystem();

        [DllImport("user32.dll")]
        public static extern IntPtr MonitorFromPoint(POINT pt, uint dwFlags);

        [DllImport("gdi32.dll")]
        public static extern IntPtr CreateCompatibleDC(IntPtr hdc);

        [DllImport("gdi32.dll")]
        [return: MarshalAs(UnmanagedType.Bool)]
        public static extern bool DeleteDC(IntPtr hdc);

        [DllImport("gdi32.dll")]
        public static extern IntPtr SelectObject(IntPtr hdc, IntPtr hObject);

        [DllImport("gdi32.dll")]
        [return: MarshalAs(UnmanagedType.Bool)]
        public static extern bool DeleteObject(IntPtr hObject);

        public const uint KEYEVENTF_EXTENDEDKEY = 0x0001;
        public const uint KEYEVENTF_KEYUP = 0x0002;
        private const uint MAPVK_VK_TO_VSC_EX = 4;

        private static bool IsExtendedKey(int vk, uint scanEx)
        {
            if ((scanEx & 0xFF00) == 0xE000 || (scanEx & 0xFF00) == 0xE100) return true;
            return vk == 0xA3 || vk == 0xA5 || vk == 0x5B || vk == 0x5C ||
                   vk == 0x21 || vk == 0x22 || vk == 0x23 || vk == 0x24 ||
                   vk == 0x25 || vk == 0x26 || vk == 0x27 || vk == 0x28 ||
                   vk == 0x2D || vk == 0x2E;
        }

        public static bool SendKey(int vk, bool keyUp)
        {
            uint scanEx = MapVirtualKey((uint)vk, MAPVK_VK_TO_VSC_EX);
            if (scanEx == 0) scanEx = MapVirtualKey((uint)vk, 0);
            uint flags = keyUp ? KEYEVENTF_KEYUP : 0u;
            if (IsExtendedKey(vk, scanEx)) flags |= KEYEVENTF_EXTENDEDKEY;

            INPUT input = new INPUT();
            input.type = 1;
            input.u.ki.wVk = (ushort)vk;
            input.u.ki.wScan = (ushort)(scanEx & 0xFF);
            input.u.ki.dwFlags = flags;
            input.u.ki.time = 0;
            input.u.ki.dwExtraInfo = IntPtr.Zero;
            INPUT[] inputs = new INPUT[] { input };
            return SendInput(1, inputs, Marshal.SizeOf(typeof(INPUT))) == 1;
        }

        public static bool IsKeyDownPhysically(int vk)
        {
            return (GetAsyncKeyState(vk) & 0x8000) != 0;
        }

        public static int GetWindowDpi(IntPtr hwnd)
        {
            try
            {
                uint dpi = GetDpiForWindow(hwnd);
                if (dpi >= 72 && dpi <= 768) return (int)dpi;
            }
            catch
            {
            }
            try
            {
                uint dpi = GetDpiForSystem();
                if (dpi >= 72 && dpi <= 768) return (int)dpi;
            }
            catch
            {
            }
            return 96;
        }
    }

    internal sealed class ShortcutSpec
    {
        public readonly List<int> Keys;
        public readonly string Display;
        public readonly string Raw;

        private static readonly Dictionary<string, int> NamedKeys = BuildNamedKeys();

        private ShortcutSpec(List<int> keys, string display, string raw)
        {
            Keys = keys;
            Display = display;
            Raw = raw;
        }

        private static Dictionary<string, int> BuildNamedKeys()
        {
            Dictionary<string, int> d = new Dictionary<string, int>(StringComparer.OrdinalIgnoreCase);
            d["leftctrl"] = 0xA2;
            d["lctrl"] = 0xA2;
            d["rightctrl"] = 0xA3;
            d["rctrl"] = 0xA3;
            d["ctrl"] = 0x11;
            d["control"] = 0x11;
            d["leftalt"] = 0xA4;
            d["lalt"] = 0xA4;
            d["rightalt"] = 0xA5;
            d["ralt"] = 0xA5;
            d["alt"] = 0x12;
            d["menu"] = 0x12;
            d["leftshift"] = 0xA0;
            d["lshift"] = 0xA0;
            d["rightshift"] = 0xA1;
            d["rshift"] = 0xA1;
            d["shift"] = 0x10;
            d["lwin"] = 0x5B;
            d["leftwin"] = 0x5B;
            d["win"] = 0x5B;
            d["cmd"] = 0x5B;
            d["command"] = 0x5B;
            d["rwin"] = 0x5C;
            d["rightwin"] = 0x5C;
            d["space"] = 0x20;
            d["enter"] = 0x0D;
            d["return"] = 0x0D;
            d["tab"] = 0x09;
            d["esc"] = 0x1B;
            d["escape"] = 0x1B;
            d["backspace"] = 0x08;
            d["delete"] = 0x2E;
            d["del"] = 0x2E;
            d["insert"] = 0x2D;
            d["home"] = 0x24;
            d["end"] = 0x23;
            d["pageup"] = 0x21;
            d["pagedown"] = 0x22;
            d["up"] = 0x26;
            d["down"] = 0x28;
            d["left"] = 0x25;
            d["right"] = 0x27;
            d["capslock"] = 0x14;
            return d;
        }

        public static string ReadSettingsJson()
        {
            string appData = Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData);
            string[] candidates = new string[]
            {
                Path.Combine(appData, "Typeless.exe", "app-settings.json"),
                Path.Combine(appData, "Typeless", "app-settings.json")
            };

            foreach (string path in candidates)
            {
                try
                {
                    if (File.Exists(path))
                    {
                        return File.ReadAllText(path, Encoding.UTF8);
                    }
                }
                catch
                {
                }
            }
            return null;
        }

        public static ShortcutSpec LoadFeature(string json, string featureKey, string featureLabel, string fallbackRaw, out string notice)
        {
            notice = null;
            ShortcutSpec fallback = Parse(fallbackRaw);

            if (json == null)
            {
                notice = "未找到 Typeless 设置，已使用默认" + featureLabel + "快捷键 " + fallback.Display;
                return fallback;
            }

            Match match = Regex.Match(json, "\"" + Regex.Escape(featureKey) + "\"\\s*:\\s*\\[\\s*\"([^\"]+)\"");
            if (!match.Success)
            {
                notice = "无法读取 Typeless 的" + featureLabel + "快捷键，已使用默认 " + fallback.Display;
                return fallback;
            }

            string raw = match.Groups[1].Value;
            ShortcutSpec spec = Parse(raw);
            if (spec == null)
            {
                notice = "暂不支持这个" + featureLabel + "快捷键：" + raw + "。需要包含 Ctrl / Alt / Shift / Win，且不能是 Fn。";
            }
            return spec;
        }

        public static ShortcutSpec Load(out string notice)
        {
            return LoadFeature(ReadSettingsJson(), "dictationMode", "听写", "LeftCtrl+LeftAlt", out notice);
        }

        private static ShortcutSpec Parse(string raw)
        {
            if (string.IsNullOrEmpty(raw)) return null;
            string[] parts = raw.Split(new char[] { '+' }, StringSplitOptions.RemoveEmptyEntries);
            List<int> modifiers = new List<int>();
            List<int> regulars = new List<int>();

            foreach (string part in parts)
            {
                string token = part.Trim();
                if (token.Length == 0) continue;

                int vk;
                if (!TryResolveKey(token, out vk)) return null;
                if (modifiers.Contains(vk) || regulars.Contains(vk)) continue;
                if (IsModifier(vk)) modifiers.Add(vk);
                else regulars.Add(vk);
            }

            if (modifiers.Count == 0) return null;
            List<int> keys = new List<int>(modifiers.Count + regulars.Count);
            keys.AddRange(modifiers);
            keys.AddRange(regulars);

            List<string> labels = new List<string>(keys.Count);
            for (int i = 0; i < keys.Count; i++) labels.Add(LabelFor(keys[i]));
            return new ShortcutSpec(keys, string.Join(" + ", labels.ToArray()), raw);
        }

        private static bool TryResolveKey(string token, out int vk)
        {
            string normalized = token.Replace(" ", "").Replace("-", "").Replace("_", "");
            if (NamedKeys.TryGetValue(normalized, out vk)) return true;

            if (normalized.Length == 1)
            {
                char c = char.ToUpperInvariant(normalized[0]);
                if ((c >= 'A' && c <= 'Z') || (c >= '0' && c <= '9'))
                {
                    vk = (int)c;
                    return true;
                }
            }

            if (normalized.Length >= 2 && normalized[0] == 'F')
            {
                int n;
                if (int.TryParse(normalized.Substring(1), NumberStyles.Integer, CultureInfo.InvariantCulture, out n) && n >= 1 && n <= 24)
                {
                    vk = 0x70 + n - 1;
                    return true;
                }
            }

            vk = 0;
            return false;
        }

        private static bool IsModifier(int vk)
        {
            return vk == 0x11 || vk == 0x12 || vk == 0x10 || vk == 0x5B || vk == 0x5C ||
                   vk == 0xA2 || vk == 0xA3 || vk == 0xA4 || vk == 0xA5 || vk == 0xA0 || vk == 0xA1;
        }

        private static string LabelFor(int vk)
        {
            if (vk == 0xA3) return "右 Ctrl";
            if (vk == 0x11 || vk == 0xA2) return "Ctrl";
            if (vk == 0xA5) return "右 Alt";
            if (vk == 0x12 || vk == 0xA4) return "Alt";
            if (vk == 0xA1) return "右 Shift";
            if (vk == 0x10 || vk == 0xA0) return "Shift";
            if (vk == 0x5C) return "右 Win";
            if (vk == 0x5B) return "Win";
            if (vk == 0x20) return "Space";
            if (vk == 0x0D) return "Enter";
            if (vk == 0x09) return "Tab";
            if (vk == 0x1B) return "Esc";
            if (vk >= 0x70 && vk <= 0x87) return "F" + (vk - 0x6F).ToString(CultureInfo.InvariantCulture);
            if ((vk >= 0x41 && vk <= 0x5A) || (vk >= 0x30 && vk <= 0x39)) return ((char)vk).ToString();
            return "VK" + vk.ToString("X2", CultureInfo.InvariantCulture);
        }

        public bool AnyKeyPhysicallyDown()
        {
            for (int i = 0; i < Keys.Count; i++)
            {
                if (Native.IsKeyDownPhysically(Keys[i])) return true;
            }
            return false;
        }

        public bool Tap()
        {
            int pressed = 0;
            bool ok = true;
            bool sawModifier = false;
            bool pausedBeforeRegular = false;
            try
            {
                for (int i = 0; i < Keys.Count; i++)
                {
                    bool isMod = IsModifier(Keys[i]);
                    if (!isMod && sawModifier && !pausedBeforeRegular)
                    {
                        Thread.Sleep(15);
                        pausedBeforeRegular = true;
                    }
                    if (!Native.SendKey(Keys[i], false))
                    {
                        ok = false;
                        break;
                    }
                    if (isMod) sawModifier = true;
                    pressed++;
                }
                if (ok) Thread.Sleep(90);
                return ok;
            }
            finally
            {
                bool releasedRegular = false;
                for (int i = pressed - 1; i >= 0; i--)
                {
                    bool isMod = IsModifier(Keys[i]);
                    if (isMod && releasedRegular)
                    {
                        Thread.Sleep(15);
                        releasedRegular = false;
                    }
                    Native.SendKey(Keys[i], true);
                    if (!isMod) releasedRegular = true;
                }
            }
        }

    }

    internal enum MicStatus
    {
        Unknown,
        Inactive,
        Active
    }

    internal sealed class MicWatcher
    {
        private const string BasePath =
            @"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\microphone\NonPackaged";

        private readonly List<string> subKeys = new List<string>();

        public MicWatcher()
        {
            Refresh();
        }

        public bool Refresh()
        {
            bool added = false;
            try
            {
                using (RegistryKey baseKey = Registry.CurrentUser.OpenSubKey(BasePath))
                {
                    if (baseKey == null) return false;
                    string[] names = baseKey.GetSubKeyNames();
                    for (int i = 0; i < names.Length; i++)
                    {
                        if (names[i].EndsWith("#Typeless.exe", StringComparison.OrdinalIgnoreCase))
                        {
                            string full = BasePath + "\\" + names[i];
                            if (!ContainsKey(full))
                            {
                                subKeys.Add(full);
                                added = true;
                            }
                        }
                    }
                }
            }
            catch
            {
            }
            return added;
        }

        private bool ContainsKey(string path)
        {
            for (int i = 0; i < subKeys.Count; i++)
            {
                if (string.Equals(subKeys[i], path, StringComparison.OrdinalIgnoreCase)) return true;
            }
            return false;
        }

        public bool Available
        {
            get { return subKeys.Count > 0; }
        }

        public int KeyCount
        {
            get { return subKeys.Count; }
        }

        public MicStatus Read()
        {
            if (subKeys.Count == 0) return MicStatus.Unknown;
            bool sawData = false;
            DateTime now = DateTime.UtcNow;

            for (int i = 0; i < subKeys.Count; i++)
            {
                try
                {
                    using (RegistryKey key = Registry.CurrentUser.OpenSubKey(subKeys[i]))
                    {
                        if (key == null) continue;
                        long start = ReadLong(key, "LastUsedTimeStart");
                        long stop = ReadLong(key, "LastUsedTimeStop");
                        if (start <= 0) continue;
                        sawData = true;

                        DateTime startUtc;
                        try { startUtc = DateTime.FromFileTimeUtc(start); }
                        catch { continue; }

                        bool recent = (now - startUtc).TotalMinutes <= 30.0;
                        bool isActive = recent && (stop <= 0 || stop < start);
                        if (isActive) return MicStatus.Active;
                    }
                }
                catch
                {
                }
            }

            return sawData ? MicStatus.Inactive : MicStatus.Unknown;
        }

        private static long ReadLong(RegistryKey key, string name)
        {
            try
            {
                object value = key.GetValue(name);
                if (value == null) return 0;
                if (value is long) return (long)value;
                if (value is int) return (long)(int)value;
                if (value is byte[])
                {
                    byte[] bytes = (byte[])value;
                    if (bytes.Length >= 8)
                    {
                        return BitConverter.ToInt64(bytes, 0);
                    }
                }
                return Convert.ToInt64(value, CultureInfo.InvariantCulture);
            }
            catch
            {
                return 0;
            }
        }
    }

    internal sealed class SoftColorTable : ProfessionalColorTable
    {
        public override Color MenuItemSelected { get { return Color.FromArgb(242, 246, 237); } }
        public override Color MenuItemBorder { get { return Color.FromArgb(201, 214, 190); } }
        public override Color ToolStripDropDownBackground { get { return Color.FromArgb(253, 253, 250); } }
        public override Color ImageMarginGradientBegin { get { return Color.FromArgb(253, 253, 250); } }
        public override Color ImageMarginGradientMiddle { get { return Color.FromArgb(253, 253, 250); } }
        public override Color ImageMarginGradientEnd { get { return Color.FromArgb(253, 253, 250); } }
        public override Color SeparatorDark { get { return Color.FromArgb(231, 235, 226); } }
        public override Color SeparatorLight { get { return Color.FromArgb(253, 253, 250); } }
    }

    internal sealed class FloatForm : Form
    {
        private enum WorkMode
        {
            Dictation,
            Translation,
            AskAnything
        }

        private enum SessionPhase
        {
            Idle,
            Starting,
            Active,
            Stopping
        }

        private const int LogicalCanvas = 104;
        private const float IdleIconSize = 42f;
        private const float ActiveIconSize = 84f;
        private const int AutoStopSeconds = 600;
        private const double StartVerifySeconds = 2.0;
        private const double StopVerifySeconds = 2.0;

        private readonly string stateDir;
        private readonly string stateFile;
        private readonly string modeFile;
        private readonly string logFile;
        private readonly MicWatcher micWatcher;
        private bool micFeedback;
        private DateTime nextMicRescan;

        private WorkMode mode = WorkMode.Dictation;
        private WorkMode? pendingMode;
        private ShortcutSpec dictationShortcut;
        private string dictationNotice;
        private ShortcutSpec translationShortcut;
        private string translationNotice;
        private ShortcutSpec askShortcut;
        private string askNotice;
        private ShortcutSpec activeShortcut;
        private WorkMode activeMode = WorkMode.Dictation;
        private Bitmap icon;
        private Bitmap translationIcon;
        private Bitmap askIcon;
        private Bitmap surface;
        private ToolTip tip;
        private System.Windows.Forms.Timer timer;
        private Font menuFont;
        private ContextMenuStrip menu;
        private ToolStripMenuItem dictationMenuItem;
        private ToolStripMenuItem translationMenuItem;
        private ToolStripMenuItem askMenuItem;
        private ToolStripMenuItem reloadItem;
        private ToolStripMenuItem skipOnboardingItem;
        private Font menuHeaderFont;
        private volatile bool skippingOnboarding;

        private float scale = 1f;
        private Point center;
        private SessionPhase phase = SessionPhase.Idle;
        private DateTime phaseDeadline;
        private DateTime sessionStartedAt;
        private DateTime nextMicPoll;
        private int startRetries;
        private int stopRetries;
        private bool autoStopAttempted;
        private float visualSize = IdleIconSize;
        private bool mouseDown;
        private bool dragging;
        private Point dragMouseStart;
        private Point dragWindowStart;
        private bool layeredFailureLogged;
        private bool disposed;
        private bool exitStopSent;

        public FloatForm()
        {
            stateDir = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData), "TypelessFloat");
            stateFile = Path.Combine(stateDir, "position.txt");
            modeFile = Path.Combine(stateDir, "mode.txt");
            logFile = Path.Combine(stateDir, "app.log");

            try { Directory.CreateDirectory(stateDir); } catch { }

            mode = LoadMode();
            LoadAllShortcuts(true);

            micWatcher = new MicWatcher();
            micFeedback = micWatcher.Available;
            Log("mic feedback: " + (micFeedback ? "available (" + micWatcher.KeyCount + " keys)" : "unavailable"));

            icon = LoadIcon();
            translationIcon = BuildTintedIcon(icon, 122f, 1.02f, 0.96f);
            askIcon = BuildTintedIcon(icon, 186f, 1.04f, 0.95f);
            tip = new ToolTip();
            tip.InitialDelay = 450;
            tip.ReshowDelay = 100;
            tip.AutoPopDelay = 5000;
            tip.ShowAlways = true;
            UpdateToolTip();

            menuFont = new Font("Microsoft YaHei UI", 9f, FontStyle.Regular, GraphicsUnit.Point);
            BuildMenu();
            timer = new System.Windows.Forms.Timer();
            timer.Interval = 40;
            timer.Tick += OnTimerTick;

            bool saved = TryLoadCenter(out center);
            if (!saved) center = DefaultCenter();
            scale = SystemScale();
            Size = new Size(Scale(LogicalCanvas), Scale(LogicalCanvas));
            Location = new Point(center.X - Width / 2, center.Y - Height / 2);

            Text = "Typeless 悬浮听写";
            FormBorderStyle = FormBorderStyle.None;
            ShowInTaskbar = false;
            StartPosition = FormStartPosition.Manual;
            TopMost = true;
            AutoScaleMode = AutoScaleMode.None;
            MinimumSize = Size.Empty;
            MaximumSize = Size.Empty;
            SetStyle(ControlStyles.UserPaint | ControlStyles.AllPaintingInWmPaint | ControlStyles.OptimizedDoubleBuffer, true);

            try
            {
                Icon appIcon = Icon.ExtractAssociatedIcon(Application.ExecutablePath);
                if (appIcon != null) this.Icon = appIcon;
            }
            catch
            {
            }
        }

        private ShortcutSpec ShortcutFor(WorkMode targetMode)
        {
            if (targetMode == WorkMode.Translation) return translationShortcut;
            if (targetMode == WorkMode.AskAnything) return askShortcut;
            return dictationShortcut;
        }

        private string NoticeFor(WorkMode targetMode)
        {
            if (targetMode == WorkMode.Translation) return translationNotice;
            if (targetMode == WorkMode.AskAnything) return askNotice;
            return dictationNotice;
        }

        private static string ModeLabel(WorkMode targetMode)
        {
            if (targetMode == WorkMode.Translation) return "翻译";
            if (targetMode == WorkMode.AskAnything) return "询问";
            return "听写";
        }

        private static string ModeMenuTitle(WorkMode targetMode)
        {
            if (targetMode == WorkMode.Translation) return "翻译";
            if (targetMode == WorkMode.AskAnything) return "询问任何问题";
            return "听写";
        }

        private ShortcutSpec SessionShortcut
        {
            get { return activeShortcut != null ? activeShortcut : ShortcutFor(mode); }
        }

        protected override bool ShowWithoutActivation
        {
            get { return true; }
        }

        protected override CreateParams CreateParams
        {
            get
            {
                CreateParams cp = base.CreateParams;
                cp.ExStyle |= Native.WS_EX_NOACTIVATE | Native.WS_EX_TOOLWINDOW | Native.WS_EX_LAYERED;
                return cp;
            }
        }

        protected override void OnHandleCreated(EventArgs e)
        {
            base.OnHandleCreated(e);
            ApplyRealDpiAndBounds();
            Render();
            Native.SetWindowPos(Handle, Native.HWND_TOPMOST, Left, Top, Width, Height, Native.SWP_NOACTIVATE);
        }

        protected override void OnShown(EventArgs e)
        {
            base.OnShown(e);
            Native.SetWindowPos(Handle, Native.HWND_TOPMOST, 0, 0, 0, 0,
                Native.SWP_NOMOVE | Native.SWP_NOSIZE | Native.SWP_NOACTIVATE);
        }

        protected override void WndProc(ref Message m)
        {
            if (m.Msg == Native.WM_MOUSEACTIVATE)
            {
                m.Result = (IntPtr)Native.MA_NOACTIVATE;
                return;
            }

            if (m.Msg == Native.WM_NCHITTEST)
            {
                int sx = (short)((long)m.LParam & 0xFFFF);
                int sy = (short)(((long)m.LParam >> 16) & 0xFFFF);
                Point p = PointToClient(new Point(sx, sy));
                bool hit = false;
                if (surface != null && p.X >= 0 && p.Y >= 0 && p.X < surface.Width && p.Y < surface.Height)
                {
                    try { hit = surface.GetPixel(p.X, p.Y).A > 150; } catch { hit = false; }
                }
                m.Result = (IntPtr)(hit ? Native.HTCLIENT : Native.HTTRANSPARENT);
                return;
            }

            if (m.Msg == Native.WM_DPICHANGED)
            {
                HandleDpiChanged(m);
                return;
            }

            if (m.Msg == Native.WM_ENDSESSION && m.WParam != IntPtr.Zero)
            {
                StopForShutdown();
            }

            base.WndProc(ref m);
        }

        protected override void OnMouseDown(MouseEventArgs e)
        {
            if (e.Button == MouseButtons.Left)
            {
                mouseDown = true;
                dragging = false;
                dragMouseStart = Control.MousePosition;
                dragWindowStart = Location;
                Capture = true;
            }
            base.OnMouseDown(e);
        }

        protected override void OnMouseMove(MouseEventArgs e)
        {
            if (mouseDown)
            {
                Point current = Control.MousePosition;
                int dx = current.X - dragMouseStart.X;
                int dy = current.Y - dragMouseStart.Y;
                if (!dragging && (Math.Abs(dx) > 5 || Math.Abs(dy) > 5))
                {
                    dragging = true;
                    Cursor = Cursors.SizeAll;
                    Log("drag start");
                }
                if (dragging)
                {
                    int nx = dragWindowStart.X + dx;
                    int ny = dragWindowStart.Y + dy;
                    Rectangle vs = SystemInformation.VirtualScreen;
                    int visible = Scale(24);
                    nx = Math.Max(vs.Left - Width + visible, Math.Min(vs.Right - visible, nx));
                    ny = Math.Max(vs.Top, Math.Min(vs.Bottom - visible, ny));
                    Native.SetWindowPos(Handle, IntPtr.Zero, nx, ny, 0, 0,
                        Native.SWP_NOSIZE | Native.SWP_NOZORDER | Native.SWP_NOACTIVATE);
                    center = new Point(nx + Width / 2, ny + Height / 2);
                }
                return;
            }

            Cursor = Cursors.Hand;
            base.OnMouseMove(e);
        }

        protected override void OnMouseEnter(EventArgs e)
        {
            if (!mouseDown) Cursor = Cursors.Hand;
            base.OnMouseEnter(e);
        }

        protected override void OnMouseLeave(EventArgs e)
        {
            if (!mouseDown) Cursor = Cursors.Default;
            base.OnMouseLeave(e);
        }

        protected override void OnMouseUp(MouseEventArgs e)
        {
            if (e.Button == MouseButtons.Left)
            {
                bool wasDragging = dragging;
                mouseDown = false;
                dragging = false;
                Capture = false;

                if (wasDragging)
                {
                    SnapToNearestScreen();
                    SaveCenter();
                    Log("drag end " + Left.ToString(CultureInfo.InvariantCulture) + "," + Top.ToString(CultureInfo.InvariantCulture));
                    Cursor = Cursors.Hand;
                }
                else
                {
                    ToggleSession();
                }
            }
            else if (e.Button == MouseButtons.Right)
            {
                if (phase == SessionPhase.Active) StopSession();
                ShowMenu();
            }
            base.OnMouseUp(e);
        }

        protected override void OnMouseCaptureChanged(EventArgs e)
        {
            if (mouseDown && !Capture)
            {
                mouseDown = false;
                dragging = false;
                Cursor = Cursors.Hand;
            }
            base.OnMouseCaptureChanged(e);
        }

        protected override void OnFormClosing(FormClosingEventArgs e)
        {
            bool forced = e.CloseReason == CloseReason.WindowsShutDown ||
                          e.CloseReason == CloseReason.TaskManagerClosing;
            if (!forced && (phase == SessionPhase.Starting || phase == SessionPhase.Stopping))
            {
                e.Cancel = true;
                Warn("请稍候，正在同步" + ModeLabel(activeMode) + "状态");
                return;
            }
            if (forced) StopForShutdown();
            else if (phase == SessionPhase.Active) StopForExit();

            if (timer != null) timer.Stop();
            SaveCenter();
            base.OnFormClosing(e);
        }

        protected override void Dispose(bool disposing)
        {
            if (disposing && !disposed)
            {
                disposed = true;
                if (timer != null) { timer.Stop(); timer.Dispose(); timer = null; }
                if (menu != null) { menu.Dispose(); menu = null; }
                if (menuHeaderFont != null) { menuHeaderFont.Dispose(); menuHeaderFont = null; }
                if (tip != null) { tip.Dispose(); tip = null; }
                if (menuFont != null) { menuFont.Dispose(); menuFont = null; }
                if (icon != null) { icon.Dispose(); icon = null; }
                if (translationIcon != null) { translationIcon.Dispose(); translationIcon = null; }
                if (askIcon != null) { askIcon.Dispose(); askIcon = null; }
                if (surface != null) { surface.Dispose(); surface = null; }
            }
            base.Dispose(disposing);
        }

        private void ToggleSession()
        {
            if (phase == SessionPhase.Starting)
            {
                TogglePendingSession(SessionPhase.Stopping);
                return;
            }
            if (phase == SessionPhase.Stopping)
            {
                TogglePendingSession(SessionPhase.Starting);
                return;
            }
            if (phase == SessionPhase.Active)
            {
                StopSession();
                return;
            }
            StartSession();
        }

        private void TogglePendingSession(SessionPhase target)
        {
            ShortcutSpec current = SessionShortcut;
            if (current == null)
            {
                string notice = NoticeFor(activeMode);
                Warn(notice == null ? "没有可用的" + ModeLabel(activeMode) + "快捷键" : notice);
                return;
            }
            if (!current.Tap())
            {
                Warn("发送快捷键失败，请检查权限");
                Log("tap during verification failed, error=" + Marshal.GetLastWin32Error().ToString(CultureInfo.InvariantCulture));
                return;
            }

            DateTime now = DateTime.UtcNow;
            phase = target;
            phaseDeadline = now.AddSeconds(target == SessionPhase.Starting ? StartVerifySeconds : StopVerifySeconds);
            nextMicPoll = now;
            if (target == SessionPhase.Starting)
            {
                pendingMode = null;
                startRetries = 0;
                sessionStartedAt = now;
                autoStopAttempted = false;
            }
            else
            {
                stopRetries = 0;
            }
            timer.Start();
            Log("tap toggle during verification: " + target + " " + current.Raw);
            Render();
        }

        private void RefreshMicFeedback(string reason)
        {
            bool wasAvailable = micFeedback;
            bool added = micWatcher.Refresh();
            micFeedback = micWatcher.Available;
            if (!wasAvailable && micFeedback)
            {
                Log("mic feedback enabled (" + reason + ", " + micWatcher.KeyCount + " keys)");
            }
            else if (added && micFeedback)
            {
                Log("mic feedback updated (" + reason + ", " + micWatcher.KeyCount + " keys)");
            }
        }

        private void StartSession()
        {
            ShortcutSpec current = ShortcutFor(mode);
            string notice = NoticeFor(mode);
            if (current == null)
            {
                Warn(notice == null ? "没有可用的" + ModeLabel(mode) + "快捷键" : notice);
                return;
            }
            if (!IsTypelessRunning())
            {
                Warn("Typeless 没有运行");
                return;
            }
            if (current.AnyKeyPhysicallyDown())
            {
                Warn("请先松开正在按住的快捷键");
                return;
            }

            RefreshMicFeedback("start");

            DateTime now = DateTime.UtcNow;
            if (micFeedback && micWatcher.Read() == MicStatus.Active)
            {
                activeShortcut = current;
                activeMode = mode;
                phase = SessionPhase.Active;
                sessionStartedAt = now;
                startRetries = 0;
                autoStopAttempted = false;
                timer.Start();
                Render();
                Warn("Typeless 已在录音，再点一下结束");
                return;
            }

            if (!current.Tap())
            {
                Warn("发送快捷键失败，请检查权限");
                Log("tap start failed, error=" + Marshal.GetLastWin32Error().ToString(CultureInfo.InvariantCulture));
                return;
            }

            activeShortcut = current;
            activeMode = mode;
            sessionStartedAt = now;
            startRetries = 0;
            autoStopAttempted = false;
            if (micFeedback)
            {
                phase = SessionPhase.Starting;
                phaseDeadline = now.AddSeconds(StartVerifySeconds);
                nextMicPoll = now;
            }
            else
            {
                phase = SessionPhase.Active;
                nextMicRescan = now.AddMilliseconds(500);
            }
            timer.Start();
            Log("tap start (" + ModeLabel(mode) + "): " + current.Raw + (micFeedback ? " (verify)" : ""));
            Render();
        }

        private void StopSession()
        {
            if (phase != SessionPhase.Active) return;
            if (!micFeedback) RefreshMicFeedback("stop");
            ShortcutSpec current = SessionShortcut;
            if (current == null)
            {
                EnterIdle();
                return;
            }
            if (!current.Tap())
            {
                Warn("发送快捷键失败，请检查权限");
                Log("tap stop failed, error=" + Marshal.GetLastWin32Error().ToString(CultureInfo.InvariantCulture));
                return;
            }

            DateTime now = DateTime.UtcNow;
            stopRetries = 0;
            Log("tap stop (" + ModeLabel(activeMode) + "): " + current.Raw + (micFeedback ? " (verify)" : ""));
            if (micFeedback)
            {
                phase = SessionPhase.Stopping;
                phaseDeadline = now.AddSeconds(StopVerifySeconds);
                nextMicPoll = now;
            }
            else
            {
                EnterIdle();
            }
            timer.Start();
            Render();
        }

        private void EnterIdle()
        {
            phase = SessionPhase.Idle;
            activeShortcut = null;
            if (pendingMode.HasValue)
            {
                WorkMode queued = pendingMode.Value;
                pendingMode = null;
                ApplyMode(queued, true);
            }
        }

        private void UpdateSessionFromMic()
        {
            if (!micFeedback || phase == SessionPhase.Idle) return;
            MicStatus status = micWatcher.Read();
            DateTime now = DateTime.UtcNow;
            ShortcutSpec current = SessionShortcut;

            if (phase == SessionPhase.Starting)
            {
                if (status != MicStatus.Active && now >= phaseDeadline)
                {
                    RefreshMicFeedback("start verify");
                    status = micWatcher.Read();
                }

                if (status == MicStatus.Active)
                {
                    phase = SessionPhase.Active;
                    Log("start confirmed");
                }
                else if (now >= phaseDeadline)
                {
                    if (status == MicStatus.Inactive && startRetries < 1 && current != null)
                    {
                        startRetries++;
                        if (current.Tap())
                        {
                            DateTime retryNow = DateTime.UtcNow;
                            phaseDeadline = retryNow.AddSeconds(StartVerifySeconds);
                            nextMicPoll = retryNow;
                            Log("retry start tap");
                        }
                        else
                        {
                            EnterIdle();
                            Warn("Typeless 没有开始，请再点一次");
                        }
                    }
                    else
                    {
                        EnterIdle();
                        Log("start not confirmed, status=" + status + " retries=" + startRetries);
                        Warn("Typeless 没有开始，请再点一次");
                    }
                }
            }
            else if (phase == SessionPhase.Active)
            {
                if (status == MicStatus.Inactive)
                {
                    EnterIdle();
                    Log("mic stopped outside button");
                }
            }
            else if (phase == SessionPhase.Stopping)
            {
                if (status == MicStatus.Inactive)
                {
                    EnterIdle();
                    Log("stop confirmed");
                }
                else if (now >= phaseDeadline)
                {
                    if (status == MicStatus.Active && stopRetries < 1 && current != null)
                    {
                        stopRetries++;
                        if (current.Tap())
                        {
                            DateTime retryNow = DateTime.UtcNow;
                            phaseDeadline = retryNow.AddSeconds(StopVerifySeconds);
                            nextMicPoll = retryNow;
                            Log("retry stop tap");
                        }
                        else
                        {
                            pendingMode = null;
                            phase = SessionPhase.Active;
                            Warn("还没有结束，请再点一次");
                        }
                    }
                    else if (status == MicStatus.Active)
                    {
                        pendingMode = null;
                        phase = SessionPhase.Active;
                        Log("stop not confirmed after retries");
                        Warn("还没有结束，请再点一次");
                    }
                    else
                    {
                        EnterIdle();
                        Log("stop unverified, reset idle");
                    }
                }
            }
        }

        private void StopForExit()
        {
            if (exitStopSent) return;
            exitStopSent = true;
            try
            {
                if (!micFeedback) RefreshMicFeedback("exit");
                ShortcutSpec current = SessionShortcut;
                if (current == null) return;
                bool shouldTap = !micFeedback || micWatcher.Read() == MicStatus.Active;
                if (!shouldTap)
                {
                    Log("exit: mic already stopped");
                    return;
                }
                if (current.Tap()) Log("exit stop tap");
                else Log("exit stop tap failed");
            }
            catch
            {
            }
            finally
            {
                phase = SessionPhase.Idle;
                activeShortcut = null;
                pendingMode = null;
            }
        }

        private void StopForShutdown()
        {
            if (exitStopSent) return;
            exitStopSent = true;
            try
            {
                if (!micFeedback) RefreshMicFeedback("shutdown");
                ShortcutSpec current = SessionShortcut;
                if (current == null) return;
                bool shouldTap = micFeedback
                    ? micWatcher.Read() == MicStatus.Active
                    : phase != SessionPhase.Idle;
                if (shouldTap)
                {
                    if (current.Tap()) Log("shutdown stop tap");
                    else Log("shutdown stop tap failed");
                }
            }
            catch
            {
            }
            finally
            {
                phase = SessionPhase.Idle;
                activeShortcut = null;
                pendingMode = null;
            }
        }

        private void OnTimerTick(object sender, EventArgs e)
        {
            DateTime now = DateTime.UtcNow;
            if (!micFeedback && phase != SessionPhase.Idle && now >= nextMicRescan)
            {
                nextMicRescan = now.AddMilliseconds(1000);
                RefreshMicFeedback("active poll");
                if (micFeedback) nextMicPoll = now;
            }

            if (micFeedback && phase != SessionPhase.Idle && now >= nextMicPoll)
            {
                nextMicPoll = now.AddMilliseconds(250);
                UpdateSessionFromMic();
            }

            if (phase == SessionPhase.Active && !autoStopAttempted &&
                (now - sessionStartedAt).TotalSeconds >= AutoStopSeconds)
            {
                autoStopAttempted = true;
                WorkMode endingMode = activeMode;
                Log("auto stop");
                StopSession();
                Warn("已自动结束" + ModeLabel(endingMode));
            }

            float target = phase == SessionPhase.Idle ? IdleIconSize : ActiveIconSize;
            float diff = target - visualSize;
            if (Math.Abs(diff) > 0.35f)
            {
                visualSize += diff * 0.22f;
            }
            else
            {
                visualSize = target;
            }

            bool animating = Math.Abs(visualSize - target) > 0.05f;
            if (animating) Render();
            if (phase == SessionPhase.Idle && !animating) timer.Stop();
        }

        private void Warn(string message)
        {
            Log("warn: " + message);
            try { tip.Show(message, this, Width, Height / 2, 2400); } catch { }
        }

        private void BuildMenu()
        {
            menu = new ContextMenuStrip();
            menu.Font = menuFont;
            menu.ShowImageMargin = false;
            menu.ShowCheckMargin = false;
            menu.BackColor = Color.FromArgb(253, 253, 250);
            menu.ForeColor = Color.FromArgb(52, 58, 48);
            menu.Renderer = new ToolStripProfessionalRenderer(new SoftColorTable());
            menu.Padding = new Padding(2);

            menuHeaderFont = new Font(menuFont, FontStyle.Bold);

            dictationMenuItem = new ToolStripMenuItem();
            dictationMenuItem.Click += delegate { SwitchModeTo(WorkMode.Dictation); };
            menu.Items.Add(dictationMenuItem);

            translationMenuItem = new ToolStripMenuItem();
            translationMenuItem.Click += delegate { SwitchModeTo(WorkMode.Translation); };
            menu.Items.Add(translationMenuItem);

            askMenuItem = new ToolStripMenuItem();
            askMenuItem.Click += delegate { SwitchModeTo(WorkMode.AskAnything); };
            menu.Items.Add(askMenuItem);

            menu.Items.Add(new ToolStripSeparator());

            reloadItem = new ToolStripMenuItem("重新读取 Typeless 快捷键");
            reloadItem.Click += delegate
            {
                ReloadShortcut();
            };
            menu.Items.Add(reloadItem);

            skipOnboardingItem = new ToolStripMenuItem("跳过新手配置");
            skipOnboardingItem.Click += delegate
            {
                SkipTypelessOnboarding();
            };
            menu.Items.Add(skipOnboardingItem);
            menu.Items.Add(new ToolStripSeparator());

            ToolStripMenuItem quit = new ToolStripMenuItem("退出");
            quit.Click += delegate
            {
                BeginInvoke(new MethodInvoker(Close));
            };
            menu.Items.Add(quit);

            menu.Opening += delegate
            {
                if (phase == SessionPhase.Idle) LoadAllShortcuts(false);
                UpdateMenu();
            };
        }

        private void UpdateModeMenuItem(ToolStripMenuItem item, WorkMode targetMode)
        {
            if (item == null) return;
            bool selected = mode == targetMode;
            ShortcutSpec spec = ShortcutFor(targetMode);
            string shortcutText = spec == null ? "快捷键暂不支持" : spec.Display;
            item.Text = (selected ? "● " : "○ ") + ModeMenuTitle(targetMode) + " · " + shortcutText;
            item.Font = selected ? menuHeaderFont : menuFont;
            item.Enabled = phase == SessionPhase.Idle || phase == SessionPhase.Stopping;
        }

        private void UpdateMenu()
        {
            UpdateModeMenuItem(dictationMenuItem, WorkMode.Dictation);
            UpdateModeMenuItem(translationMenuItem, WorkMode.Translation);
            UpdateModeMenuItem(askMenuItem, WorkMode.AskAnything);
            if (reloadItem != null) reloadItem.Enabled = phase == SessionPhase.Idle;
            if (skipOnboardingItem != null)
            {
                skipOnboardingItem.Enabled = !skippingOnboarding && (phase == SessionPhase.Idle || phase == SessionPhase.Stopping);
                skipOnboardingItem.Text = skippingOnboarding ? "正在跳过新手配置..." : "跳过新手配置";
            }
        }

        private void ShowMenu()
        {
            if (menu != null) menu.Show(Cursor.Position);
        }

        private void SwitchModeTo(WorkMode target)
        {
            if (target == mode && !pendingMode.HasValue) return;
            if (phase == SessionPhase.Stopping)
            {
                pendingMode = target == mode ? (WorkMode?)null : target;
                Log("mode switch queued: " + ModeLabel(target));
                return;
            }
            if (phase != SessionPhase.Idle)
            {
                Warn("请稍候，正在同步状态");
                return;
            }
            ApplyMode(target, true);
        }

        private void ApplyMode(WorkMode target, bool notify)
        {
            if (ShortcutFor(target) == null)
            {
                LoadAllShortcuts(false);
            }
            ShortcutSpec spec = ShortcutFor(target);
            string notice = NoticeFor(target);
            if (spec == null)
            {
                Warn(notice == null ? "没有可用的" + ModeLabel(target) + "快捷键" : notice);
                return;
            }

            mode = target;
            SaveMode(mode);
            UpdateToolTip();
            Render();
            Log("mode switched: " + ModeLabel(mode) + " (" + spec.Raw + " / " + spec.Display + ")");

            if (notify)
            {
                if (notice != null) Warn(notice);
                else
                {
                    try { tip.Show("已切换为" + ModeMenuTitle(mode) + "（" + spec.Display + "）", this, Width, Height / 2, 1800); } catch { }
                }
            }
        }

        private void UpdateToolTip()
        {
            if (tip == null) return;
            ShortcutSpec currentSpec = ShortcutFor(mode);
            string label = ModeLabel(mode);
            string title = ModeMenuTitle(mode);
            string shortcutText = currentSpec == null ? "" : "（" + currentSpec.Display + "）";
            tip.SetToolTip(this,
                title + "模式" + shortcutText + "\n点击开始" + label + "，再点一下结束\n右键切换模式或退出");
        }

        private void LoadAllShortcuts(bool logInitial)
        {
            string prevDictRaw = dictationShortcut == null ? null : dictationShortcut.Raw;
            string prevTransRaw = translationShortcut == null ? null : translationShortcut.Raw;
            string prevAskRaw = askShortcut == null ? null : askShortcut.Raw;

            string json = ShortcutSpec.ReadSettingsJson();
            string dNotice;
            ShortcutSpec dSpec = ShortcutSpec.LoadFeature(json, "dictationMode", "听写", "LeftCtrl+LeftAlt", out dNotice);
            string tNotice;
            ShortcutSpec tSpec = ShortcutSpec.LoadFeature(json, "translationMode", "翻译", "RightAlt+RightShift", out tNotice);
            string aNotice;
            ShortcutSpec aSpec = ShortcutSpec.LoadFeature(json, "askAnythingMode", "询问", "RightAlt+Space", out aNotice);

            dictationShortcut = dSpec;
            dictationNotice = dNotice;
            translationShortcut = tSpec;
            translationNotice = tNotice;
            askShortcut = aSpec;
            askNotice = aNotice;

            if (logInitial)
            {
                if (dNotice != null) Log("dictation shortcut: " + dNotice);
                if (dSpec != null) Log("dictation shortcut loaded: " + dSpec.Raw + " (" + dSpec.Display + ")");
                if (tNotice != null) Log("translation shortcut: " + tNotice);
                if (tSpec != null) Log("translation shortcut loaded: " + tSpec.Raw + " (" + tSpec.Display + ")");
                if (aNotice != null) Log("ask shortcut: " + aNotice);
                if (aSpec != null) Log("ask shortcut loaded: " + aSpec.Raw + " (" + aSpec.Display + ")");
                Log("initial mode: " + ModeLabel(mode));
            }
            else
            {
                string newDictRaw = dSpec == null ? null : dSpec.Raw;
                string newTransRaw = tSpec == null ? null : tSpec.Raw;
                string newAskRaw = aSpec == null ? null : aSpec.Raw;
                if (prevDictRaw != newDictRaw && dSpec != null)
                {
                    Log("dictation shortcut synced: " + dSpec.Raw + " (" + dSpec.Display + ")");
                }
                if (prevTransRaw != newTransRaw && tSpec != null)
                {
                    Log("translation shortcut synced: " + tSpec.Raw + " (" + tSpec.Display + ")");
                }
                if (prevAskRaw != newAskRaw && aSpec != null)
                {
                    Log("ask shortcut synced: " + aSpec.Raw + " (" + aSpec.Display + ")");
                }
                if (prevDictRaw != newDictRaw || prevTransRaw != newTransRaw || prevAskRaw != newAskRaw)
                {
                    UpdateToolTip();
                }
            }
        }

        private void ReloadShortcut()
        {
            string json = ShortcutSpec.ReadSettingsJson();
            string dNotice;
            ShortcutSpec dUpdated = ShortcutSpec.LoadFeature(json, "dictationMode", "听写", "LeftCtrl+LeftAlt", out dNotice);
            string tNotice;
            ShortcutSpec tUpdated = ShortcutSpec.LoadFeature(json, "translationMode", "翻译", "RightAlt+RightShift", out tNotice);
            string aNotice;
            ShortcutSpec aUpdated = ShortcutSpec.LoadFeature(json, "askAnythingMode", "询问", "RightAlt+Space", out aNotice);

            if (dUpdated != null) dictationShortcut = dUpdated;
            dictationNotice = dNotice;
            if (tUpdated != null) translationShortcut = tUpdated;
            translationNotice = tNotice;
            if (aUpdated != null) askShortcut = aUpdated;
            askNotice = aNotice;
            UpdateToolTip();

            ShortcutSpec current = ShortcutFor(mode);
            string currentNotice = NoticeFor(mode);
            if (current == null)
            {
                Warn(currentNotice == null ? "没有可用的" + ModeLabel(mode) + "快捷键" : currentNotice);
                return;
            }

            Log("shortcuts reloaded: dictation=" + (dictationShortcut == null ? "null" : dictationShortcut.Raw) +
                ", translation=" + (translationShortcut == null ? "null" : translationShortcut.Raw) +
                ", ask=" + (askShortcut == null ? "null" : askShortcut.Raw));
            if (currentNotice != null) Warn(currentNotice);
            else
            {
                try { tip.Show(ModeLabel(mode) + "快捷键已更新：" + current.Display, this, Width, Height / 2, 1800); } catch { }
            }
        }

        private void SkipTypelessOnboarding()
        {
            if (skippingOnboarding) return;
            if (phase != SessionPhase.Idle)
            {
                Warn("请先结束当前录音，再点击跳过新手配置");
                return;
            }

            string onboardingPath = FindTypelessOnboardingPath();
            if (onboardingPath == null)
            {
                Warn("未找到 Typeless 新手配置文件");
                return;
            }

            skippingOnboarding = true;
            Log("skip onboarding started: " + onboardingPath);
            try { tip.Show("正在跳过新手配置并重启 Typeless...", this, Width, Height / 2, 2200); } catch { }

            ThreadPool.QueueUserWorkItem(delegate
            {
                string resultMessage = null;
                bool isWarning = false;
                try
                {
                    string exePath = FindTypelessExePath();

                    // Stop all Typeless processes first so Electron does not flush stale onboarding state on exit
                    Process[] procs = Process.GetProcessesByName("Typeless");
                    if (procs.Length > 0)
                    {
                        for (int i = 0; i < procs.Length; i++)
                        {
                            try
                            {
                                if (string.IsNullOrEmpty(exePath))
                                {
                                    try { exePath = procs[i].MainModule.FileName; } catch { }
                                }
                                if (!procs[i].HasExited) procs[i].Kill();
                            }
                            catch
                            {
                            }
                        }
                        for (int i = 0; i < procs.Length; i++)
                        {
                            try { procs[i].WaitForExit(3000); } catch { }
                            try { procs[i].Dispose(); } catch { }
                        }
                        Thread.Sleep(500);
                    }

                    // Backup current file into TypelessFloat state directory
                    try
                    {
                        Directory.CreateDirectory(stateDir);
                        File.Copy(onboardingPath, Path.Combine(stateDir, "app-onboarding.json.bak"), true);
                    }
                    catch
                    {
                    }

                    string json = File.ReadAllText(onboardingPath, Encoding.UTF8);
                    string updated = PatchOnboardingJson(json);
                    File.WriteAllText(onboardingPath, updated, new UTF8Encoding(false));
                    Log("skip onboarding patched: " + onboardingPath);

                    if (!string.IsNullOrEmpty(exePath) && File.Exists(exePath))
                    {
                        ProcessStartInfo psi = new ProcessStartInfo();
                        psi.FileName = exePath;
                        psi.WorkingDirectory = Path.GetDirectoryName(exePath);
                        psi.UseShellExecute = true;
                        Process.Start(psi);
                        Log("skip onboarding relaunched: " + exePath);
                        resultMessage = "已跳过新手配置，正在重启 Typeless";
                    }
                    else
                    {
                        Log("skip onboarding done, Typeless exe not found for auto-relaunch");
                        resultMessage = "已跳过新手配置，请重新打开 Typeless";
                    }
                }
                catch (Exception ex)
                {
                    Log("skip onboarding failed: " + ex.Message);
                    resultMessage = "跳过新手配置失败：" + ex.Message;
                    isWarning = true;
                }
                finally
                {
                    skippingOnboarding = false;
                }

                try
                {
                    if (IsHandleCreated && !disposed)
                    {
                        BeginInvoke((MethodInvoker)delegate
                        {
                            if (disposed) return;
                            if (isWarning) Warn(resultMessage);
                            else
                            {
                                try { tip.Show(resultMessage, this, Width, Height / 2, 2600); } catch { }
                            }
                        });
                    }
                }
                catch
                {
                }
            });
        }

        private static string FindTypelessOnboardingPath()
        {
            string appData = Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData);
            string[] candidates = new string[]
            {
                Path.Combine(appData, "Typeless.exe", "app-onboarding.json"),
                Path.Combine(appData, "Typeless", "app-onboarding.json")
            };
            for (int i = 0; i < candidates.Length; i++)
            {
                try
                {
                    if (File.Exists(candidates[i])) return candidates[i];
                }
                catch
                {
                }
            }
            return null;
        }

        private static string FindTypelessExePath()
        {
            try
            {
                Process[] procs = Process.GetProcessesByName("Typeless");
                for (int i = 0; i < procs.Length; i++)
                {
                    try
                    {
                        string path = procs[i].MainModule.FileName;
                        if (!string.IsNullOrEmpty(path) && File.Exists(path))
                        {
                            for (int j = i; j < procs.Length; j++) procs[j].Dispose();
                            return path;
                        }
                    }
                    catch
                    {
                    }
                    procs[i].Dispose();
                }
            }
            catch
            {
            }

            string localAppData = Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData);
            string[] fallbacks = new string[]
            {
                Path.Combine(localAppData, "Programs", "Typeless", "Typeless.exe"),
                Path.Combine(localAppData, "Typeless", "Typeless.exe")
            };
            for (int i = 0; i < fallbacks.Length; i++)
            {
                try
                {
                    if (File.Exists(fallbacks[i])) return fallbacks[i];
                }
                catch
                {
                }
            }
            return null;
        }

        private static string PatchOnboardingJson(string json)
        {
            if (string.IsNullOrEmpty(json) || json.Trim().Length == 0)
            {
                json = "{}";
            }
            json = SetJsonField(json, "isCompleted", "true");
            json = SetJsonField(json, "onboardingTryItPlaygroundIsCompleted", "true");
            json = SetJsonField(json, "onboardingStep", "\"end_page\"");
            json = SetJsonField(json, "onboardingMaxReachedStep", "\"end_page\"");
            return json;
        }

        private static string SetJsonField(string json, string key, string rawValue)
        {
            string pattern = "\"" + Regex.Escape(key) + "\"\\s*:\\s*(?:true|false|null|\"(?:\\\\.|[^\"\\\\])*\"|-?\\d+(?:\\.\\d+)?)";
            Regex regex = new Regex(pattern);
            if (regex.IsMatch(json))
            {
                return regex.Replace(json, delegate { return "\"" + key + "\": " + rawValue; }, 1);
            }

            int closeIdx = json.LastIndexOf('}');
            if (closeIdx < 0)
            {
                return "{\n\t\"" + key + "\": " + rawValue + "\n}";
            }

            string before = json.Substring(0, closeIdx).TrimEnd();
            string after = json.Substring(closeIdx);
            bool isEmptyObj = before.EndsWith("{", StringComparison.Ordinal);
            string prefix = isEmptyObj ? "\n\t" : ",\n\t";
            return before + prefix + "\"" + key + "\": " + rawValue + "\n" + after;
        }

        private WorkMode LoadMode()
        {
            try
            {
                if (File.Exists(modeFile))
                {
                    string text = File.ReadAllText(modeFile, Encoding.ASCII).Trim();
                    if (string.Equals(text, "translation", StringComparison.OrdinalIgnoreCase))
                    {
                        return WorkMode.Translation;
                    }
                    if (string.Equals(text, "ask", StringComparison.OrdinalIgnoreCase))
                    {
                        return WorkMode.AskAnything;
                    }
                }
            }
            catch
            {
            }
            return WorkMode.Dictation;
        }

        private void SaveMode(WorkMode value)
        {
            try
            {
                Directory.CreateDirectory(stateDir);
                string token = value == WorkMode.Translation ? "translation" : (value == WorkMode.AskAnything ? "ask" : "dictation");
                File.WriteAllText(modeFile, token, Encoding.ASCII);
            }
            catch
            {
            }
        }

        private void HandleDpiChanged(Message m)
        {
            try
            {
                int newDpi = (int)(m.WParam.ToInt64() & 0xFFFF);
                if (newDpi >= 72 && newDpi <= 768) scale = newDpi / 96f;

                Native.RECT r = (Native.RECT)Marshal.PtrToStructure(m.LParam, typeof(Native.RECT));
                int px = Scale(LogicalCanvas);
                Point suggested = new Point((r.Left + r.Right) / 2, (r.Top + r.Bottom) / 2);
                center = ClampCenter(suggested, px, Screen.FromPoint(suggested));
                Size = new Size(px, px);
                Location = new Point(center.X - px / 2, center.Y - px / 2);
                Render();
                Native.SetWindowPos(Handle, Native.HWND_TOPMOST, Left, Top, Width, Height, Native.SWP_NOACTIVATE);
            }
            catch (Exception ex)
            {
                Log("dpi change failed: " + ex.Message);
            }
            m.Result = IntPtr.Zero;
        }

        private void ApplyRealDpiAndBounds()
        {
            int dpi = Native.GetWindowDpi(Handle);
            scale = Math.Max(0.75f, Math.Min(3.0f, dpi / 96f));
            int px = Scale(LogicalCanvas);
            Screen screen = Screen.FromPoint(center);
            center = ClampCenter(center, px, screen);
            Size = new Size(px, px);
            Location = new Point(center.X - px / 2, center.Y - px / 2);
            SaveCenter();
        }

        private int Scale(int logical)
        {
            return Math.Max(1, (int)Math.Round(logical * scale, MidpointRounding.AwayFromZero));
        }

        private float SystemScale()
        {
            try
            {
                uint dpi = Native.GetDpiForSystem();
                if (dpi >= 72 && dpi <= 768) return dpi / 96f;
            }
            catch
            {
            }
            using (Graphics g = Graphics.FromHwnd(IntPtr.Zero))
            {
                return g.DpiX / 96f;
            }
        }

        private Point DefaultCenter()
        {
            Rectangle wa = Screen.PrimaryScreen.WorkingArea;
            float s = SystemScale();
            int x = wa.Right - (int)Math.Round(76 * s);
            int y = wa.Top + wa.Height / 2;
            return new Point(x, y);
        }

        private Point ClampCenter(Point c, int pixelSize, Screen screen)
        {
            Rectangle wa = screen.WorkingArea;
            int inset = Scale(10);
            int half = pixelSize / 2;
            int minX = wa.Left + half - inset;
            int maxX = wa.Right - half + inset;
            int minY = wa.Top + half - inset;
            int maxY = wa.Bottom - half + inset;
            if (minX > maxX) { minX = maxX = wa.Left + wa.Width / 2; }
            if (minY > maxY) { minY = maxY = wa.Top + wa.Height / 2; }
            c.X = Math.Max(minX, Math.Min(maxX, c.X));
            c.Y = Math.Max(minY, Math.Min(maxY, c.Y));
            return c;
        }

        private void SnapToNearestScreen()
        {
            Screen screen = Screen.FromPoint(new Point(Left + Width / 2, Top + Height / 2));
            Point newCenter = ClampCenter(new Point(Left + Width / 2, Top + Height / 2), Width, screen);
            center = newCenter;
            int nx = newCenter.X - Width / 2;
            int ny = newCenter.Y - Height / 2;
            if (nx != Left || ny != Top)
            {
                Native.SetWindowPos(Handle, IntPtr.Zero, nx, ny, 0, 0,
                    Native.SWP_NOSIZE | Native.SWP_NOZORDER | Native.SWP_NOACTIVATE);
            }
        }

        private bool TryLoadCenter(out Point result)
        {
            result = Point.Empty;
            try
            {
                if (!File.Exists(stateFile)) return false;
                string[] parts = File.ReadAllText(stateFile).Split(',');
                int x;
                int y;
                if (parts.Length >= 2 &&
                    int.TryParse(parts[0].Trim(), NumberStyles.Integer, CultureInfo.InvariantCulture, out x) &&
                    int.TryParse(parts[1].Trim(), NumberStyles.Integer, CultureInfo.InvariantCulture, out y))
                {
                    Rectangle vs = SystemInformation.VirtualScreen;
                    if (x > vs.Left - 200 && x < vs.Right + 200 && y > vs.Top - 200 && y < vs.Bottom + 200)
                    {
                        result = new Point(x, y);
                        return true;
                    }
                }
            }
            catch
            {
            }
            return false;
        }

        private void SaveCenter()
        {
            try
            {
                Directory.CreateDirectory(stateDir);
                Point c = new Point(Left + Width / 2, Top + Height / 2);
                center = c;
                File.WriteAllText(stateFile,
                    c.X.ToString(CultureInfo.InvariantCulture) + "," + c.Y.ToString(CultureInfo.InvariantCulture),
                    Encoding.ASCII);
            }
            catch
            {
            }
        }

        private static bool IsTypelessRunning()
        {
            try
            {
                Process[] processes = Process.GetProcessesByName("Typeless");
                bool running = processes.Length > 0;
                for (int i = 0; i < processes.Length; i++) processes[i].Dispose();
                return running;
            }
            catch
            {
                return true;
            }
        }

        private Bitmap LoadIcon()
        {
            try
            {
                using (Stream stream = Assembly.GetExecutingAssembly().GetManifestResourceStream("TypelessFloat.button.png"))
                {
                    if (stream == null) return null;
                    using (Image temp = Image.FromStream(stream))
                    {
                        return new Bitmap(temp);
                    }
                }
            }
            catch (Exception ex)
            {
                Log("icon load failed: " + ex.Message);
                return null;
            }
        }

        private static Bitmap BuildTintedIcon(Bitmap source, float hueShiftDeg, float satScale, float litScale)
        {
            if (source == null) return null;
            try
            {
                int w = source.Width;
                int h = source.Height;
                Bitmap copy = new Bitmap(w, h, PixelFormat.Format32bppArgb);
                using (Graphics g = Graphics.FromImage(copy))
                {
                    g.DrawImage(source, 0, 0, w, h);
                }

                Rectangle rect = new Rectangle(0, 0, w, h);
                BitmapData data = copy.LockBits(rect, ImageLockMode.ReadWrite, PixelFormat.Format32bppArgb);
                try
                {
                    int bytes = Math.Abs(data.Stride) * h;
                    byte[] buf = new byte[bytes];
                    Marshal.Copy(data.Scan0, buf, 0, bytes);

                    for (int y = 0; y < h; y++)
                    {
                        int row = y * data.Stride;
                        for (int x = 0; x < w; x++)
                        {
                            int idx = row + x * 4;
                            byte a = buf[idx + 3];
                            if (a == 0) continue;

                            float b = buf[idx] / 255f;
                            float g = buf[idx + 1] / 255f;
                            float r = buf[idx + 2] / 255f;

                            float max = Math.Max(r, Math.Max(g, b));
                            float min = Math.Min(r, Math.Min(g, b));
                            float delta = max - min;
                            if (delta < 0.002f) continue;

                            float l = (max + min) * 0.5f;
                            float s = l > 0.5f ? delta / (2f - max - min) : delta / (max + min);

                            float hue;
                            if (max == r) hue = (g - b) / delta + (g < b ? 6f : 0f);
                            else if (max == g) hue = (b - r) / delta + 2f;
                            else hue = (r - g) / delta + 4f;
                            hue *= 60f;

                            float newHue = (hue + hueShiftDeg) % 360f;
                            if (newHue < 0f) newHue += 360f;
                            float newSat = Math.Min(1f, s * satScale);
                            float newLit = Math.Max(0f, Math.Min(1f, l * litScale));

                            float nr, ng, nb;
                            HslToRgb(newHue, newSat, newLit, out nr, out ng, out nb);

                            buf[idx] = (byte)Math.Max(0, Math.Min(255, (int)Math.Round(nb * 255f)));
                            buf[idx + 1] = (byte)Math.Max(0, Math.Min(255, (int)Math.Round(ng * 255f)));
                            buf[idx + 2] = (byte)Math.Max(0, Math.Min(255, (int)Math.Round(nr * 255f)));
                        }
                    }

                    Marshal.Copy(buf, 0, data.Scan0, bytes);
                }
                finally
                {
                    copy.UnlockBits(data);
                }
                return copy;
            }
            catch
            {
                return null;
            }
        }

        private static void HslToRgb(float h, float s, float l, out float r, out float g, out float b)
        {
            if (s <= 0.0001f)
            {
                r = g = b = l;
                return;
            }
            float q = l < 0.5f ? l * (1f + s) : l + s - l * s;
            float p = 2f * l - q;
            float hk = h / 360f;
            r = HueToChannel(p, q, hk + 1f / 3f);
            g = HueToChannel(p, q, hk);
            b = HueToChannel(p, q, hk - 1f / 3f);
        }

        private static float HueToChannel(float p, float q, float t)
        {
            if (t < 0f) t += 1f;
            if (t > 1f) t -= 1f;
            if (t < 1f / 6f) return p + (q - p) * 6f * t;
            if (t < 0.5f) return q;
            if (t < 2f / 3f) return p + (q - p) * (2f / 3f - t) * 6f;
            return p;
        }

        private void Render()
        {
            if (!IsHandleCreated || disposed) return;
            int px = Scale(LogicalCanvas);
            if (px < 48) px = 48;

            if (surface == null || surface.Width != px || surface.Height != px)
            {
                if (surface != null) surface.Dispose();
                surface = new Bitmap(px, px, PixelFormat.Format32bppArgb);
            }

            WorkMode renderMode = mode;
            Bitmap currentIcon = icon;
            if (renderMode == WorkMode.Translation && translationIcon != null) currentIcon = translationIcon;
            else if (renderMode == WorkMode.AskAnything && askIcon != null) currentIcon = askIcon;

            using (Graphics g = Graphics.FromImage(surface))
            {
                g.CompositingMode = CompositingMode.SourceOver;
                g.CompositingQuality = CompositingQuality.HighQuality;
                g.SmoothingMode = SmoothingMode.AntiAlias;
                g.InterpolationMode = InterpolationMode.HighQualityBicubic;
                g.PixelOffsetMode = PixelOffsetMode.HighQuality;
                g.Clear(Color.Transparent);
                g.ScaleTransform(scale, scale);

                float cx = LogicalCanvas / 2f;
                float cy = LogicalCanvas / 2f;

                DrawShadow(g, cx, cy, visualSize, renderMode);

                if (currentIcon != null)
                {
                    float x = cx - visualSize / 2f;
                    float y = cy - visualSize / 2f;
                    g.DrawImage(currentIcon, new RectangleF(x, y, visualSize, visualSize));
                }
                else
                {
                    RectangleF fallback = new RectangleF(cx - visualSize / 2f, cy - visualSize / 2f, visualSize, visualSize);
                    Color fallbackColor = renderMode == WorkMode.Translation
                        ? Color.FromArgb(46, 125, 232)
                        : (renderMode == WorkMode.AskAnything ? Color.FromArgb(132, 74, 232) : Color.FromArgb(120, 160, 70));
                    string fallbackGlyph = renderMode == WorkMode.Translation ? "译" : (renderMode == WorkMode.AskAnything ? "问" : "T");
                    using (Font f = new Font("Microsoft YaHei UI", visualSize * 0.36f, FontStyle.Bold, GraphicsUnit.Pixel))
                    using (SolidBrush b = new SolidBrush(fallbackColor))
                    {
                        StringFormat sf = new StringFormat();
                        sf.Alignment = StringAlignment.Center;
                        sf.LineAlignment = StringAlignment.Center;
                        g.DrawString(fallbackGlyph, f, b, fallback, sf);
                        sf.Dispose();
                    }
                }

                if (renderMode == WorkMode.Translation)
                {
                    DrawModeBadge(g, cx, cy, visualSize, "译",
                        Color.FromArgb(255, 52, 134, 248), Color.FromArgb(255, 24, 92, 206), Color.FromArgb(95, 10, 30, 70));
                }
                else if (renderMode == WorkMode.AskAnything)
                {
                    DrawModeBadge(g, cx, cy, visualSize, "问",
                        Color.FromArgb(255, 155, 91, 248), Color.FromArgb(255, 104, 50, 214), Color.FromArgb(95, 42, 14, 80));
                }
            }

            UpdateLayered();
        }

        private static void DrawShadow(Graphics g, float cx, float cy, float iconSize, WorkMode renderMode)
        {
            float radius = Math.Max(12f, iconSize / 2f - 4f);
            RectangleF shadowRect = new RectangleF(cx - radius, cy - radius + 3f, radius * 2f, radius * 2f);
            Color baseColor = renderMode == WorkMode.Translation
                ? Color.FromArgb(68, 16, 42, 82)
                : (renderMode == WorkMode.AskAnything ? Color.FromArgb(68, 46, 18, 86) : Color.FromArgb(68, 25, 40, 18));
            Color edgeColor = Color.FromArgb(0, baseColor.R, baseColor.G, baseColor.B);
            using (GraphicsPath path = new GraphicsPath())
            {
                path.AddEllipse(shadowRect);
                using (PathGradientBrush brush = new PathGradientBrush(path))
                {
                    brush.CenterColor = baseColor;
                    brush.SurroundColors = new Color[] { edgeColor };
                    brush.FocusScales = new PointF(0.45f, 0.45f);
                    g.FillPath(brush, path);
                }
            }
        }

        private static void DrawModeBadge(Graphics g, float cx, float cy, float iconSize, string label, Color topColor, Color bottomColor, Color shadowColor)
        {
            float diameter = Math.Max(16f, iconSize * 0.40f);
            float radius = diameter / 2f;
            float bx = cx + iconSize * 0.27f;
            float by = cy + iconSize * 0.27f;
            RectangleF badgeRect = new RectangleF(bx - radius, by - radius, diameter, diameter);

            RectangleF shadowRect = new RectangleF(badgeRect.X - 1f, badgeRect.Y + 0.8f, diameter + 2f, diameter + 2f);
            using (GraphicsPath shadowPath = new GraphicsPath())
            {
                shadowPath.AddEllipse(shadowRect);
                using (PathGradientBrush sb = new PathGradientBrush(shadowPath))
                {
                    sb.CenterColor = shadowColor;
                    sb.SurroundColors = new Color[] { Color.FromArgb(0, shadowColor.R, shadowColor.G, shadowColor.B) };
                    sb.FocusScales = new PointF(0.55f, 0.55f);
                    g.FillPath(sb, shadowPath);
                }
            }

            using (LinearGradientBrush fill = new LinearGradientBrush(badgeRect, topColor, bottomColor, 90f))
            {
                g.FillEllipse(fill, badgeRect);
            }
            float borderWidth = Math.Max(1.4f, diameter * 0.085f);
            using (Pen rim = new Pen(Color.FromArgb(245, 255, 255, 255), borderWidth))
            {
                g.DrawEllipse(rim, badgeRect);
            }

            FontFamily family = null;
            try
            {
                try { family = new FontFamily("Microsoft YaHei UI"); }
                catch { family = new FontFamily(System.Drawing.Text.GenericFontFamilies.SansSerif); }

                using (GraphicsPath glyph = new GraphicsPath())
                using (StringFormat sf = new StringFormat(StringFormat.GenericTypographic))
                {
                    float emSize = diameter * 0.56f;
                    glyph.AddString(label, family, (int)FontStyle.Bold, emSize, new PointF(0f, 0f), sf);
                    RectangleF bounds = glyph.GetBounds();
                    if (bounds.Width > 0f && bounds.Height > 0f)
                    {
                        float tx = bx - (bounds.Left + bounds.Width / 2f);
                        float ty = by - (bounds.Top + bounds.Height / 2f);
                        using (Matrix m = new Matrix())
                        {
                            m.Translate(tx, ty);
                            glyph.Transform(m);
                        }
                        using (SolidBrush textBrush = new SolidBrush(Color.White))
                        {
                            g.FillPath(textBrush, glyph);
                        }
                    }
                }
            }
            finally
            {
                if (family != null) family.Dispose();
            }
        }

        private void UpdateLayered()
        {
            if (!IsHandleCreated || surface == null) return;
            IntPtr screenDc = IntPtr.Zero;
            IntPtr memDc = IntPtr.Zero;
            IntPtr hBitmap = IntPtr.Zero;
            IntPtr oldBitmap = IntPtr.Zero;
            try
            {
                screenDc = Native.GetDC(IntPtr.Zero);
                memDc = Native.CreateCompatibleDC(screenDc);
                hBitmap = surface.GetHbitmap(Color.FromArgb(0));
                oldBitmap = Native.SelectObject(memDc, hBitmap);

                Native.POINT dst = new Native.POINT(Left, Top);
                Native.POINT src = new Native.POINT(0, 0);
                Native.SIZE size = new Native.SIZE(surface.Width, surface.Height);
                Native.BLENDFUNCTION blend = new Native.BLENDFUNCTION();
                blend.BlendOp = Native.AC_SRC_OVER;
                blend.BlendFlags = 0;
                blend.SourceConstantAlpha = 255;
                blend.AlphaFormat = Native.AC_SRC_ALPHA;

                if (!Native.UpdateLayeredWindow(Handle, screenDc, ref dst, ref size, memDc, ref src, 0, ref blend, Native.ULW_ALPHA))
                {
                    if (!layeredFailureLogged)
                    {
                        layeredFailureLogged = true;
                        Log("UpdateLayeredWindow failed, error=" + Marshal.GetLastWin32Error().ToString(CultureInfo.InvariantCulture));
                    }
                }
            }
            catch (Exception ex)
            {
                if (!layeredFailureLogged)
                {
                    layeredFailureLogged = true;
                    Log("UpdateLayered failed: " + ex.Message);
                }
            }
            finally
            {
                if (oldBitmap != IntPtr.Zero && memDc != IntPtr.Zero) Native.SelectObject(memDc, oldBitmap);
                if (hBitmap != IntPtr.Zero) Native.DeleteObject(hBitmap);
                if (memDc != IntPtr.Zero) Native.DeleteDC(memDc);
                if (screenDc != IntPtr.Zero) Native.ReleaseDC(IntPtr.Zero, screenDc);
            }
        }

        private void Log(string message)
        {
            try
            {
                Directory.CreateDirectory(stateDir);
                File.AppendAllText(logFile,
                    "[" + DateTime.Now.ToString("yyyy-MM-dd HH:mm:ss", CultureInfo.InvariantCulture) + "] " + message + Environment.NewLine,
                    Encoding.UTF8);
            }
            catch
            {
            }
        }
    }

    internal sealed class FloatAppContext : ApplicationContext
    {
        private readonly FloatForm form;

        public FloatAppContext(FloatForm form)
        {
            this.form = form;
            form.FormClosed += OnFormClosed;
            form.Show();
        }

        private void OnFormClosed(object sender, FormClosedEventArgs e)
        {
            ExitThread();
        }
    }

    internal static class Program
    {
        private static Mutex singleInstance;

        [STAThread]
        private static void Main()
        {
            bool createdNew;
            singleInstance = new Mutex(true, "Local\\TypelessFloat.SingleInstance", out createdNew);
            if (!createdNew) return;

            Application.EnableVisualStyles();
            Application.SetCompatibleTextRenderingDefault(false);
            Application.ThreadException += delegate(object sender, ThreadExceptionEventArgs e)
            {
                try
                {
                    Directory.CreateDirectory(Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData), "TypelessFloat"));
                    File.AppendAllText(
                        Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData), "TypelessFloat", "app.log"),
                        "[" + DateTime.Now.ToString("yyyy-MM-dd HH:mm:ss", CultureInfo.InvariantCulture) + "] unhandled: " + e.Exception + Environment.NewLine,
                        Encoding.UTF8);
                }
                catch { }
            };
            AppDomain.CurrentDomain.UnhandledException += delegate(object sender, UnhandledExceptionEventArgs e)
            {
                try
                {
                    Directory.CreateDirectory(Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData), "TypelessFloat"));
                    File.AppendAllText(
                        Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData), "TypelessFloat", "app.log"),
                        "[" + DateTime.Now.ToString("yyyy-MM-dd HH:mm:ss", CultureInfo.InvariantCulture) + "] fatal: " + e.ExceptionObject + Environment.NewLine,
                        Encoding.UTF8);
                }
                catch { }
            };

            try
            {
                Application.Run(new FloatAppContext(new FloatForm()));
            }
            catch (Exception ex)
            {
                try
                {
                    Directory.CreateDirectory(Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData), "TypelessFloat"));
                    File.AppendAllText(
                        Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData), "TypelessFloat", "app.log"),
                        "[" + DateTime.Now.ToString("yyyy-MM-dd HH:mm:ss", CultureInfo.InvariantCulture) + "] startup failed: " + ex + Environment.NewLine,
                        Encoding.UTF8);
                }
                catch { }
            }
            finally
            {
                GC.KeepAlive(singleInstance);
            }
        }
    }
}
