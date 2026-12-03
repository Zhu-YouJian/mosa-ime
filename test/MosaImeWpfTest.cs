// test/MosaImeWpfTest.cs
// 魔沙输入法 — TSF 端到端测试宿主（WPF / .NET Framework 4.x / csc，代码建窗，无 XAML）
//
// 默认宿主：WPF TextBox 的 TSF 支持比 WinForms RichEdit 更可靠。
// 防假阳性：先切英文 0x0409 布局 → 激活魔沙 profile → 断言「当前 TIP 就是魔沙」→ 才打字。
//
// 流程：设 MOSA_ROOT -> LoadLibrary(dist\MosaIME\mosa_ime.dll 或 dist\mosa_ime.dll)
//       -> DllRegisterServer -> 切英文布局 -> 400x200 窗口(TextBox, 微软雅黑 16)
//       -> MosaActivateForTest -> ActivateLanguageProfile -> GetActiveLanguageProfile/GetActiveProfile 断言
//       -> SendInput "nihao" + Space -> 等 1.5s -> 读文本框
//
// 用法：MosaImeWpfTest.exe [--no-activate]
//
// 退出码：0  = 通过（断言通过 + 上屏「你好」；--no-activate 时注册与 COM 创建成功）
//         1  = 上屏内容不符（含什么都没上屏）
//         2  = 加载/注册/COM 创建失败
//         3  = MosaActivateForTest 返回非 0
//         4  = （run_test.ps1）找不到 dist DLL
//         5  = 激活后断言当前 TIP 不是魔沙（系统 IME 抢键）——不继续打字
//        10  = TSF 链路通、引擎未就绪（上屏 "nihao"）；或激活失败时英文布局原样上屏

using System;
using System.Diagnostics;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;
using System.Windows;
using System.Windows.Input;
using System.Windows.Interop;
using System.Windows.Media;
using System.Windows.Threading;

internal static class Program
{
    private const int ExitOk = 0;
    private const int ExitFail = 1;
    private const int ExitSetup = 2;
    private const int ExitActivate = 3;
    private const int ExitProfile = 5;
    private const int ExitEngineNotReady = 10;

    private const ushort VkSpace = 0x20;
    private const uint InputKeyboard = 1;
    private const uint KeyeventfKeyup = 0x0002;
    private const uint ClsctxInprocServer = 1;
    private const uint KlfActivate = 0x0001;
    private const ushort LangidZhCn = 0x0804;

    // docs/SPEC.md §3 固定标识
    private static readonly Guid ClsidMosaIme = new Guid("7C3E2A10-9B4D-4F6E-8A21-5D0C9E7B3F41");
    private static readonly Guid GuidProfile = new Guid("A1B2C3D4-E5F6-4A7B-9C8D-0E1F2A3B4C5D");
    private static readonly Guid IidIUnknown = new Guid("00000000-0000-0000-C000-000000000046");
    private static readonly Guid ClsidTfInputProcessorProfiles = new Guid("33C53A50-F456-4884-B049-85FD643ECFED");
    private static readonly Guid GuidTfcatTipKeyboard = new Guid("34745C63-B2F0-4784-8B67-5E12C8701A31");

    private static readonly StringBuilder Log = new StringBuilder();
    private static string _logFile;
    private static IntPtr _dll = IntPtr.Zero;
    private static Application _app;
    private static Window _window;
    private static System.Windows.Controls.TextBox _textBox;
    private static ActivateFn _deactivate;
    private static bool _noActivate;

    private static readonly string MosaClsidText = ClsidMosaIme.ToString("B").ToUpperInvariant();

    [StructLayout(LayoutKind.Sequential)]
    private struct TF_INPUTPROCESSORPROFILE
    {
        public uint dwProfileType;
        public ushort langid;
        public Guid clsid;
        public Guid guidProfile;
        public Guid catid;
        public IntPtr hklSubstitute;
        public uint dwCaps;
        public IntPtr hkl;
        public uint dwFlags;
    }

    // msctf.idl: interface ITfInputProcessorProfiles : IUnknown（方法顺序必须与 vtable 完全一致）
    [ComImport]
    [Guid("1F02B6C5-7842-4EE6-8A0B-9A24183A95CA")]
    [InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    private interface ITfInputProcessorProfiles
    {
        [PreserveSig] int Register(ref Guid rclsid);
        [PreserveSig] int Unregister(ref Guid rclsid);
        [PreserveSig] int AddLanguageProfile(ref Guid rclsid, ushort langid, ref Guid guidProfile,
            [MarshalAs(UnmanagedType.LPWStr)] string pchDesc, uint cchDesc,
            [MarshalAs(UnmanagedType.LPWStr)] string pchIconFile, uint cchFile, uint uIconIndex);
        [PreserveSig] int RemoveLanguageProfile(ref Guid rclsid, ushort langid, ref Guid guidProfile);
        [PreserveSig] int EnumInputProcessorInfo(out IntPtr ppEnum);
        [PreserveSig] int GetDefaultLanguageProfile(ushort langid, ref Guid catid, out Guid pclsid, out Guid pguidProfile);
        [PreserveSig] int SetDefaultLanguageProfile(ushort langid, ref Guid rclsid, ref Guid guidProfiles);
        [PreserveSig] int ActivateLanguageProfile(ref Guid rclsid, ushort langid, ref Guid guidProfiles);
        [PreserveSig] int GetActiveLanguageProfile(ref Guid rclsid, out ushort plangid, out Guid pguidProfile);
        [PreserveSig] int GetLanguageProfileDescription(ref Guid rclsid, ushort langid, ref Guid guidProfile, out IntPtr pbstrProfile);
        [PreserveSig] int GetCurrentLanguage(out ushort plangid);
        [PreserveSig] int ChangeCurrentLanguage(ushort langid);
        [PreserveSig] int GetLanguageList(out IntPtr ppLangId, out uint pulCount);
        [PreserveSig] int EnumLanguageProfiles(ushort langid, out IntPtr ppEnum);
        [PreserveSig] int EnableLanguageProfile(ref Guid rclsid, ushort langid, ref Guid guidProfile, int fEnable);
        [PreserveSig] int IsEnabledLanguageProfile(ref Guid rclsid, ushort langid, ref Guid guidProfile, out int pfEnable);
        [PreserveSig] int EnableLanguageProfileByDefault(ref Guid rclsid, ushort langid, ref Guid guidProfile, int fEnable);
        [PreserveSig] int SubstituteKeyboardLayout(ref Guid rclsid, ushort langid, ref Guid guidProfile, IntPtr hKL);
    }

    // msctf.idl: interface ITfInputProcessorProfileMgr : IUnknown（Win8+，直接给出激活 TIP 的 clsid）
    [ComImport]
    [Guid("71C6E74C-0F28-11D8-A82A-00065B84435C")]
    [InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    private interface ITfInputProcessorProfileMgr
    {
        [PreserveSig] int ActivateProfile(uint dwProfileType, ushort langid, ref Guid clsid, ref Guid guidProfile, IntPtr hkl, uint dwFlags);
        [PreserveSig] int DeactivateProfile(uint dwProfileType, ushort langid, ref Guid clsid, ref Guid guidProfile, IntPtr hkl, uint dwFlags);
        [PreserveSig] int GetProfile(uint dwProfileType, ushort langid, ref Guid clsid, ref Guid guidProfile, IntPtr hkl, out TF_INPUTPROCESSORPROFILE pProfile);
        [PreserveSig] int EnumProfiles(ushort langid, out IntPtr ppEnum);
        [PreserveSig] int ReleaseInputProcessor(ref Guid rclsid, uint dwFlags);
        [PreserveSig] int RegisterProfile(ref Guid rclsid, ushort langid, ref Guid guidProfile,
            [MarshalAs(UnmanagedType.LPWStr)] string pchDesc, uint cchDesc,
            [MarshalAs(UnmanagedType.LPWStr)] string pchIconFile, uint cchFile, uint uIconIndex,
            IntPtr hklsubstitute, uint dwPreferredLayout, int bEnabledByDefault, uint dwFlags);
        [PreserveSig] int UnregisterProfile(ref Guid rclsid, ushort langid, ref Guid guidProfile, uint dwFlags);
        [PreserveSig] int GetActiveProfile(ref Guid catid, out TF_INPUTPROCESSORPROFILE pProfile);
    }

    [UnmanagedFunctionPointer(CallingConvention.Winapi)]
    private delegate int RegisterFn();

    [UnmanagedFunctionPointer(CallingConvention.Winapi)]
    private delegate int ActivateFn();

    [DllImport("kernel32", CharSet = CharSet.Unicode, SetLastError = true)]
    private static extern IntPtr LoadLibraryW(string lpFileName);

    [DllImport("kernel32", CharSet = CharSet.Ansi, SetLastError = true)]
    private static extern IntPtr GetProcAddress(IntPtr hModule, string lpProcName);

    [DllImport("kernel32", SetLastError = true)]
    private static extern bool FreeLibrary(IntPtr hModule);

    [DllImport("user32", SetLastError = true)]
    private static extern uint SendInput(uint nInputs, IntPtr pInputs, int cbSize);

    [DllImport("user32", EntryPoint = "SetForegroundWindow")]
    private static extern bool SetForegroundWindowNative(IntPtr hWnd);

    [DllImport("user32")]
    private static extern IntPtr GetForegroundWindow();

    [DllImport("user32")]
    private static extern int GetWindowThreadProcessId(IntPtr hWnd, out int pid);

    [DllImport("user32")]
    private static extern bool AttachThreadInput(int idAttach, int idAttachTo, bool fAttach);

    [DllImport("kernel32")]
    private static extern int GetCurrentThreadId();

    /// <summary>SetForegroundWindow is blocked by the foreground lock; attach to
    /// the current foreground thread first so the test window really gets keys.</summary>
    private static void ForceForeground(IntPtr hwnd)
    {
        IntPtr fg = GetForegroundWindow();
        int pid;
        int fgThread = GetWindowThreadProcessId(fg, out pid);
        int myThread = GetCurrentThreadId();
        bool attached = false;
        if (fgThread != 0 && fgThread != myThread)
        {
            attached = AttachThreadInput(myThread, fgThread, true);
        }
        SetForegroundWindowNative(hwnd);
        if (attached)
        {
            AttachThreadInput(myThread, fgThread, false);
        }
    }

    [DllImport("user32")]
    private static extern IntPtr GetKeyboardLayout(uint idThread);

    [DllImport("user32", CharSet = CharSet.Unicode, SetLastError = true)]
    private static extern IntPtr LoadKeyboardLayoutW(string pwszKLID, uint flags);

    [DllImport("user32", SetLastError = true)]
    private static extern IntPtr ActivateKeyboardLayout(IntPtr hkl, uint flags);

    [DllImport("imm32.dll")]
    private static extern bool ImmIsIME(IntPtr hkl);

    [DllImport("kernel32")]
    private static extern bool AttachConsole(int dwProcessId);

    [DllImport("ole32")]
    private static extern int CoInitializeEx(IntPtr pvReserved, uint dwCoInit);

    [DllImport("ole32", PreserveSig = true)]
    private static extern int CoCreateInstance(ref Guid rclsid, IntPtr pUnkOuter, uint dwClsContext, ref Guid riid, out IntPtr ppv);

    [STAThread]
    private static int Main(string[] args)
    {
        TryInitConsole();
        foreach (string a in args)
        {
            if (string.Equals(a, "--no-activate", StringComparison.OrdinalIgnoreCase) ||
                string.Equals(a, "-NoActivate", StringComparison.OrdinalIgnoreCase))
            {
                _noActivate = true;
            }
        }

        _logFile = Path.Combine(AppDomain.CurrentDomain.BaseDirectory, "last_run_wpf.log");

        int code = ExitFail;
        try
        {
            code = Run();
        }
        catch (Exception ex)
        {
            Emit("异常: " + ex);
            code = ExitFail;
        }
        finally
        {
            Teardown();
            FlushLog();
        }
        return code;
    }

    private static int Run()
    {
        Emit("=== 魔沙输入法 TSF 端到端测试（WPF 宿主）===");
        Emit(string.Format("模式: {0}   进程位数: {1}   OS: {2}",
            _noActivate ? "--no-activate（只验注册/COM）" : "完整打字", IntPtr.Size * 8, Environment.OSVersion.Version));

        string root = FindRepoRoot();
        if (root == null)
        {
            Emit("找不到仓库根（docs\\SPEC.md），退出 2");
            return ExitSetup;
        }
        Emit("仓库根: " + root);

        // 壳据 MOSA_ROOT 找 runtime\tenth.exe 与 engine\engine.th，必须在 LoadLibrary 之前设好
        string oldRoot = Environment.GetEnvironmentVariable("MOSA_ROOT");
        Environment.SetEnvironmentVariable("MOSA_ROOT", root, EnvironmentVariableTarget.Process);
        Emit("MOSA_ROOT=" + root + (string.IsNullOrEmpty(oldRoot) || oldRoot == root ? "" : "（原值 " + oldRoot + "）"));

        string dllPath = FindDll(root);
        if (dllPath == null)
        {
            Emit(@"找不到 dist\MosaIME\mosa_ime.dll 或 dist\mosa_ime.dll（先跑 shell\build.ps1），退出 2");
            return ExitSetup;
        }
        Emit("DLL: " + dllPath);

        // ---- 1. 加载 + 注册 ----
        _dll = LoadLibraryW(dllPath);
        if (_dll == IntPtr.Zero)
        {
            Emit("LoadLibrary 失败, GetLastError=" + Marshal.GetLastWin32Error() + "，退出 2");
            return ExitSetup;
        }
        Emit(string.Format("LoadLibrary OK (0x{0:X})", _dll.ToInt64()));

        int coHr = CoInitializeEx(IntPtr.Zero, 2 /* COINIT_APARTMENTTHREADED */);
        Emit(string.Format("CoInitializeEx -> 0x{0:X8}{1}", Hr(coHr), HrName(coHr)));

        if (Environment.GetEnvironmentVariable("MOSA_SKIP_REGISTER") == "1")
        {
            Emit("MOSA_SKIP_REGISTER=1，跳过 DllRegisterServer（使用已安装的注册）");
        }
        else
        {
            IntPtr pReg = GetProcAddress(_dll, "DllRegisterServer");
            if (pReg == IntPtr.Zero)
            {
                Emit("DLL 未导出 DllRegisterServer，退出 2");
                return ExitSetup;
            }
            RegisterFn register = (RegisterFn)Marshal.GetDelegateForFunctionPointer(pReg, typeof(RegisterFn));
            int regHr = register();
            Emit(string.Format("DllRegisterServer -> 0x{0:X8}{1}", Hr(regHr), HrName(regHr)));
            if (regHr < 0)
            {
                Emit(string.Format("注册失败（HRESULT 0x{0:X8}），退出 2", Hr(regHr)));
                return ExitSetup;
            }
        }

        // ---- 1b. 先切英文 0x0409 布局：确保没有中文 IME 抢键 ----
        SwitchToEnglishLayout();

        // ---- 2. 真实窗口（WPF，代码建窗）----
        _app = new Application();
        _app.ShutdownMode = ShutdownMode.OnExplicitShutdown;
        _window = new Window();
        _window.Title = "Mosa IME E2E Host (WPF)";
        _window.Width = 400;
        _window.Height = 200;
        _window.WindowStartupLocation = WindowStartupLocation.CenterScreen;
        _textBox = new System.Windows.Controls.TextBox();
        _textBox.FontFamily = new FontFamily("Microsoft YaHei");
        _textBox.FontSize = 16;
        _textBox.BorderThickness = new Thickness(0);
        _textBox.TextWrapping = TextWrapping.Wrap;
        _window.Content = _textBox;
        _window.Show();
        IntPtr hwnd = new WindowInteropHelper(_window).Handle;
        ForceForeground(hwnd);
        _window.Activate();
        _textBox.Focus();
        Keyboard.Focus(_textBox);
        Pump(400);
        Emit(string.Format("窗口已显示: 客户区 {0}x{1}, TextBox 字体 {2} {3}pt, hwnd=0x{4:X}",
            _textBox.ActualWidth, _textBox.ActualHeight, _textBox.FontFamily.Source, _textBox.FontSize, hwnd.ToInt64()));

        // ---- 3. --no-activate：只验 COM 类创建 ----
        if (_noActivate)
        {
            IntPtr punk = IntPtr.Zero;
            Guid clsid = ClsidMosaIme;
            Guid iid = IidIUnknown;
            int hr = CoCreateInstance(ref clsid, IntPtr.Zero, ClsctxInprocServer, ref iid, out punk);
            Emit(string.Format("CoCreateInstance(CLSID_MosaIme) -> 0x{0:X8}{1}", Hr(hr), HrName(hr)));
            if (punk != IntPtr.Zero)
            {
                Marshal.Release(punk);
            }
            if (hr < 0)
            {
                Emit("COM 创建失败（注册表 HKCU\\Software\\Classes\\CLSID 可能未写对），退出 2");
                return ExitSetup;
            }
            Emit("PASS: DLL 加载 + DllRegisterServer + COM 创建均成功（--no-activate，未打字）");
            return ExitOk;
        }

        // ---- 4. UI 线程激活 TSF（壳的测试钩子）----
        IntPtr pAct = GetProcAddress(_dll, "MosaActivateForTest");
        if (pAct == IntPtr.Zero)
        {
            Emit("DLL 未导出 MosaActivateForTest，退出 3");
            return ExitActivate;
        }
        IntPtr pDeact = GetProcAddress(_dll, "MosaDeactivateForTest");
        if (pDeact != IntPtr.Zero)
        {
            _deactivate = (ActivateFn)Marshal.GetDelegateForFunctionPointer(pDeact, typeof(ActivateFn));
        }
        else
        {
            Emit("警告: DLL 未导出 MosaDeactivateForTest（收尾时跳过）");
        }

        ActivateFn activate = (ActivateFn)Marshal.GetDelegateForFunctionPointer(pAct, typeof(ActivateFn));
        int actHr = activate();
        Emit(string.Format("MosaActivateForTest -> 0x{0:X8}{1}", Hr(actHr), HrName(actHr)));
        if (actHr != 0)
        {
            Emit(string.Format("TSF 激活失败（HRESULT 0x{0:X8}{1}），退出 3", Hr(actHr), HrName(actHr)));
            return ExitActivate;
        }

        // ---- 4b. 用 TSF 官方接口激活一次，并断言「当前 TIP 就是魔沙」----
        int profHr = ActivateMosaProfile();
        if (profHr != 0)
        {
            Emit(string.Format("ActivateLanguageProfile 失败（HRESULT 0x{0:X8}{1}）", Hr(profHr), HrName(profHr)));
            return RunRawLayoutFallback();
        }

        Pump(400);
        ForceForeground(hwnd);
        _window.Activate();
        _textBox.Focus();
        Keyboard.Focus(_textBox);
        Pump(250);
        IInputElement focused = Keyboard.FocusedElement;
        Emit(string.Format("前台窗口=0x{0:X}  键盘焦点={1}",
            GetForegroundWindow().ToInt64(),
            focused == null ? "(null)" : focused.GetType().Name + (focused == _textBox ? "（TextBox）" : "")));

        if (!AssertMosaIsActiveTip())
        {
            Emit("断言失败：当前激活的 TIP 不是魔沙（系统 IME 可能抢键）→ 停止打字，退出 5");
            return ExitProfile;
        }
        Emit("断言通过：当前线程激活 TIP 的 CLSID 与 GUID_PROFILE 均等于魔沙常量");

        // ---- 5. 真按键（SendInput 虚拟键，扫描码 0，不用 KEYEVENTF_UNICODE）----
        string text = TypeNihaoAndRead();
        Emit("RESULT=[" + text + "]");

        string t = text.Trim();
        if (t == "你好")
        {
            Emit("PASS: 上屏「你好」（已确认 TIP 是魔沙），TSF 链路与引擎均正常");
            return ExitOk;
        }
        if (string.Equals(t, "nihao", StringComparison.OrdinalIgnoreCase))
        {
            Emit("TSF 链路通（TIP 已确认是魔沙）、引擎未就绪（组合串原样上屏）");
            return ExitEngineNotReady;
        }
        if (t.Length == 0)
        {
            Emit("FAIL: 无任何上屏文本（壳吞键或钩子未生效）");
            return ExitFail;
        }
        Emit("FAIL: 上屏内容不符，期望「你好」或「nihao」");
        return ExitFail;
    }

    // 切到英文（0x0409）布局，彻底关掉当前线程上的中文 IME
    private static void SwitchToEnglishLayout()
    {
        IntPtr hklEn = LoadKeyboardLayoutW("00000409", KlfActivate);
        if (hklEn == IntPtr.Zero)
        {
            Emit("LoadKeyboardLayoutW(00000409) 失败, err=" + Marshal.GetLastWin32Error());
            return;
        }
        IntPtr hklOld = ActivateKeyboardLayout(hklEn, 0);
        Pump(150);
        IntPtr hklNow = GetKeyboardLayout(0);
        bool sysIme = ImmIsIME(hklNow);
        Emit(string.Format("键盘布局: 切到 0x0409（HKL=0x{0:X}，切换前 0x{1:X}，现 0x{2:X}），本线程 IME 已启用={3}",
            hklEn.ToInt64(), hklOld.ToInt64(), hklNow.ToInt64(), sysIme));
        if (sysIme)
        {
            Emit("警告: 仍有 IME 占用本线程按键，判定结果可能不可信");
        }
    }

    private static ITfInputProcessorProfiles CreateProfiles()
    {
        Type t = Type.GetTypeFromCLSID(ClsidTfInputProcessorProfiles);
        if (t == null)
        {
            return null;
        }
        object o = Activator.CreateInstance(t);
        return (ITfInputProcessorProfiles)o;
    }

    private static int ActivateMosaProfile()
    {
        try
        {
            ITfInputProcessorProfiles profiles = CreateProfiles();
            if (profiles == null)
            {
                Emit("创建 ITfInputProcessorProfiles 失败");
                return unchecked((int)0x80004005);
            }
            Guid clsid = ClsidMosaIme;
            Guid prof = GuidProfile;
            int hr = profiles.ActivateLanguageProfile(ref clsid, LangidZhCn, ref prof);
            Emit(string.Format("ActivateLanguageProfile(0x0804, CLSID_MosaIme, GUID_PROFILE) -> 0x{0:X8}{1}", Hr(hr), HrName(hr)));
            Marshal.ReleaseComObject(profiles);
            return hr;
        }
        catch (Exception ex)
        {
            Emit("ActivateLanguageProfile 异常: " + ex.Message);
            return unchecked((int)0x80004005);
        }
    }

    // 双重断言：GetActiveLanguageProfile 给 langid+guidProfile；GetActiveProfile 给 clsid+guidProfile。
    private static bool AssertMosaIsActiveTip()
    {
        bool activeOk = false;
        try
        {
            ITfInputProcessorProfiles profiles = CreateProfiles();
            if (profiles != null)
            {
                Guid clsid = ClsidMosaIme;
                ushort langid;
                Guid guid;
                int hr = profiles.GetActiveLanguageProfile(ref clsid, out langid, out guid);
                Emit(string.Format("GetActiveLanguageProfile -> 0x{0:X8}{1} langid=0x{2:X4} guidProfile={3}",
                    Hr(hr), HrName(hr), langid, guid.ToString("B").ToUpperInvariant()));
                activeOk = hr >= 0 && langid == LangidZhCn && guid == GuidProfile;
                Marshal.ReleaseComObject(profiles);
            }
        }
        catch (Exception ex)
        {
            Emit("GetActiveLanguageProfile 异常: " + ex.Message);
        }

        bool tipProbed = false;
        bool tipOk = false;
        try
        {
            Type t = Type.GetTypeFromCLSID(ClsidTfInputProcessorProfiles);
            ITfInputProcessorProfileMgr mgr = (ITfInputProcessorProfileMgr)Activator.CreateInstance(t);
            Guid catid = GuidTfcatTipKeyboard;
            TF_INPUTPROCESSORPROFILE p;
            int hr2 = mgr.GetActiveProfile(ref catid, out p);
            Emit(string.Format("GetActiveProfile(KEYBOARD) -> 0x{0:X8}{1} clsid={2} guidProfile={3} langid=0x{4:X4}",
                Hr(hr2), HrName(hr2), p.clsid.ToString("B").ToUpperInvariant(),
                p.guidProfile.ToString("B").ToUpperInvariant(), p.langid));
            tipProbed = hr2 >= 0;
            tipOk = tipProbed && p.clsid == ClsidMosaIme && p.guidProfile == GuidProfile;
            Marshal.ReleaseComObject(mgr);
        }
        catch (Exception ex)
        {
            Emit("GetActiveProfile 异常（该 API 需要 Win8+）: " + ex.Message);
        }

        Emit(string.Format("断言明细: GetActiveLanguageProfile={0}, GetActiveProfile={1}（期望 clsid={2} guidProfile={3} langid=0x0804）",
            activeOk ? "通过" : "不通过",
            tipProbed ? (tipOk ? "通过" : "不通过") : "不可用",
            MosaClsidText, GuidProfile.ToString("B").ToUpperInvariant()));

        return tipProbed ? (activeOk && tipOk) : activeOk;
    }

    // 激活失败时：英文布局原样打字，验证注入链路；「你好」绝不算成功
    private static int RunRawLayoutFallback()
    {
        Emit("激活失败：退回英文布局只验证注入链路，不判定为「你好」成功");
        IntPtr hklEn = LoadKeyboardLayoutW("00000409", KlfActivate);
        if (hklEn != IntPtr.Zero)
        {
            ActivateKeyboardLayout(hklEn, 0);
        }
        Pump(300);
        IntPtr hwnd = new WindowInteropHelper(_window).Handle;
        ForceForeground(hwnd);
        _window.Activate();
        _textBox.Focus();
        Keyboard.Focus(_textBox);
        Pump(250);

        string text = TypeNihaoAndRead();
        Emit("RESULT=[" + text + "]");
        string t = text.Trim();
        if (string.Equals(t, "nihao", StringComparison.OrdinalIgnoreCase))
        {
            Emit("注入链路正常（英文布局原样上屏），但 TSF 未激活 → 退出 10");
            return ExitEngineNotReady;
        }
        if (t == "你好")
        {
            Emit("异常：未激活却出中文，说明有别的 IME 抢键 → 退出 1");
            return ExitFail;
        }
        Emit("异常：英文布局下既不是 nihao 也不是「你好」→ 退出 1");
        return ExitFail;
    }

    private static string TypeNihaoAndRead()
    {
        _textBox.Text = string.Empty;
        _textBox.CaretIndex = 0;
        const string keys = "NIHAO";
        for (int i = 0; i < keys.Length; i++)
        {
            uint n = SendKey((ushort)keys[i]);
            Emit(string.Format("SendInput {0} -> {1}", keys[i], n == 2 ? "ok" : "失败(" + n + "/2, err=" + Marshal.GetLastWin32Error() + ")"));
            Pump(90);
        }
        string pauseMs = Environment.GetEnvironmentVariable("MOSA_PAUSE_MS");
        if (!string.IsNullOrEmpty(pauseMs))
        {
            int ms;
            if (int.TryParse(pauseMs, out ms) && ms > 0)
            {
                Pump(ms); // keep the composition + candidate window on screen for screenshots
            }
        }
        uint nSpace = SendKey(VkSpace);
        Emit(string.Format("SendInput SPACE -> {0}", nSpace == 2 ? "ok" : "失败(" + nSpace + "/2, err=" + Marshal.GetLastWin32Error() + ")"));

        Emit("等待 1500ms ...");
        Pump(1500);
        return _textBox.Text;
    }

    // 打包布局优先，其次单文件布局
    private static string FindDll(string root)
    {
        string[] rels = { @"dist\MosaIME\mosa_ime.dll", @"dist\mosa_ime.dll" };
        foreach (string rel in rels)
        {
            if (File.Exists(rel))
            {
                return Path.GetFullPath(rel);
            }
        }
        foreach (string rel in rels)
        {
            string p = Path.Combine(root, rel);
            if (File.Exists(p))
            {
                return p;
            }
        }
        return null;
    }

    private static string FindRepoRoot()
    {
        string probe = AppDomain.CurrentDomain.BaseDirectory;
        for (int i = 0; i < 8 && !string.IsNullOrEmpty(probe); i++)
        {
            if (File.Exists(Path.Combine(probe, "docs", "SPEC.md")))
            {
                return probe.TrimEnd(Path.DirectorySeparatorChar);
            }
            probe = Path.GetDirectoryName(probe.TrimEnd(Path.DirectorySeparatorChar));
        }
        probe = Environment.CurrentDirectory;
        for (int i = 0; i < 8 && !string.IsNullOrEmpty(probe); i++)
        {
            if (File.Exists(Path.Combine(probe, "docs", "SPEC.md")))
            {
                return probe.TrimEnd(Path.DirectorySeparatorChar);
            }
            probe = Path.GetDirectoryName(probe);
        }
        return null;
    }

    // 手写 INPUT 缓冲区：x64 = 40 字节（union 偏移 8），x86 = 28 字节（偏移 4）
    private static uint SendKey(ushort vk)
    {
        bool x64 = IntPtr.Size == 8;
        int size = x64 ? 40 : 28;
        int u = x64 ? 8 : 4;
        byte[] buf = new byte[size * 2];

        Put32(buf, 0, InputKeyboard);          // 事件 0: keydown
        Put16(buf, u, vk);                     //   wVk
        Put16(buf, u + 2, 0);                  //   wScan = 0
        Put32(buf, u + 4, 0);                  //   dwFlags = 0
        Put32(buf, u + 8, 0);                  //   time

        Put32(buf, size, InputKeyboard);       // 事件 1: keyup
        Put16(buf, size + u, vk);
        Put16(buf, size + u + 2, 0);
        Put32(buf, size + u + 4, KeyeventfKeyup);

        GCHandle handle = GCHandle.Alloc(buf, GCHandleType.Pinned);
        try
        {
            return SendInput(2, handle.AddrOfPinnedObject(), size);
        }
        finally
        {
            handle.Free();
        }
    }

    private static void Put16(byte[] b, int off, ushort v)
    {
        b[off] = (byte)(v & 0xFF);
        b[off + 1] = (byte)((v >> 8) & 0xFF);
    }

    private static void Put32(byte[] b, int off, uint v)
    {
        b[off] = (byte)(v & 0xFF);
        b[off + 1] = (byte)((v >> 8) & 0xFF);
        b[off + 2] = (byte)((v >> 16) & 0xFF);
        b[off + 3] = (byte)((v >> 24) & 0xFF);
    }

    // WPF 消息泵：每 5ms 跑一个 DispatcherFrame，TSF 按键回调才有机会执行
    private static void Pump(int milliseconds)
    {
        Stopwatch sw = Stopwatch.StartNew();
        Dispatcher dispatcher = Dispatcher.CurrentDispatcher;
        while (sw.ElapsedMilliseconds < milliseconds)
        {
            DispatcherFrame frame = new DispatcherFrame();
            DispatcherTimer timer = new DispatcherTimer(DispatcherPriority.Background, dispatcher);
            timer.Interval = TimeSpan.FromMilliseconds(5);
            timer.Tick += delegate { frame.Continue = false; };
            timer.Start();
            Dispatcher.PushFrame(frame);
            timer.Stop();
        }
    }

    private static uint Hr(int hr)
    {
        return unchecked((uint)hr);
    }

    private static string HrName(int hr)
    {
        switch (unchecked((uint)hr))
        {
            case 0x00000000: return " (S_OK)";
            case 0x00000001: return " (S_FALSE)";
            case 0x80004001: return " (E_NOTIMPL)";
            case 0x80004002: return " (E_NOINTERFACE)";
            case 0x80004005: return " (E_FAIL)";
            case 0x80070005: return " (E_ACCESSDENIED)";
            case 0x80070057: return " (E_INVALIDARG)";
            case 0x80040154: return " (REGDB_E_CLASSNOTREG)";
            case 0x800401F0: return " (CO_E_NOTINITIALIZED)";
            case 0x8007007E: return " (ERROR_MOD_NOT_FOUND)";
            default: return "";
        }
    }

    private static void Teardown()
    {
        if (_deactivate != null)
        {
            try
            {
                int dh = _deactivate();
                Emit(string.Format("MosaDeactivateForTest -> 0x{0:X8}{1}", Hr(dh), HrName(dh)));
            }
            catch (Exception ex)
            {
                Emit("MosaDeactivateForTest 异常: " + ex.Message);
            }
            _deactivate = null;
            try { Pump(300); }
            catch { }
        }
        if (_window != null)
        {
            try { _window.Close(); }
            catch { }
            try { Pump(200); }
            catch { }
            _window = null;
            _textBox = null;
        }
        if (_app != null)
        {
            try { _app.Shutdown(); }
            catch { }
            _app = null;
        }
        if (_dll != IntPtr.Zero)
        {
            bool ok = FreeLibrary(_dll);
            Emit("FreeLibrary: " + (ok ? "ok" : "失败"));
            _dll = IntPtr.Zero;
        }
    }

    private static void TryInitConsole()
    {
        try { Console.OutputEncoding = new UTF8Encoding(false); }
        catch { }
        try { AttachConsole(-1); }
        catch { }
    }

    private static void Emit(string s)
    {
        Log.AppendLine(s);
        try
        {
            Console.WriteLine(s);
            Console.Out.Flush();
        }
        catch
        {
        }
    }

    private static void FlushLog()
    {
        try
        {
            if (!string.IsNullOrEmpty(_logFile))
            {
                File.WriteAllText(_logFile, Log.ToString(), new UTF8Encoding(false));
            }
        }
        catch
        {
        }
    }
}
