using Microsoft.Win32;
using System;
using System.Diagnostics;
using System.IO;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Windows.Forms;

internal static class Setup
{
    static readonly string Local = Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData);
    static readonly string Install = Path.Combine(Local, "Programs", "Posta");
    static readonly Installation Files = new Installation(Install);
    static readonly string Shortcut = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.Programs), "Posta.lnk");
    const string Caps = @"Software\Posta\Capabilities";
    const string Classes = @"Software\Classes\";
    const string Product = @"Software\Microsoft\Windows\CurrentVersion\Uninstall\Posta";
    const string Run = @"Software\Microsoft\Windows\CurrentVersion\Run";
    const string Registered = @"Software\RegisteredApplications";

    [DllImport("shell32.dll")]
    static extern void SHChangeNotify(int change, uint flags, IntPtr one, IntPtr two);

    static void CheckPath(string path)
    {
        if ((Directory.Exists(path) || File.Exists(path)) && (File.GetAttributes(path) & FileAttributes.ReparsePoint) != 0)
            throw new IOException("目标路径包含重定向，请检查 " + path);
    }

    static bool removing = false;

    static string Read(string path, string name)
    {
        using (var key = Registry.CurrentUser.OpenSubKey(path))
            return key == null ? null : key.GetValue(name) as string;
    }

    static RegistryKey OpenForWrite(string path)
    {
        var existing = Registry.CurrentUser.OpenSubKey(path, true);
        if (existing != null || removing) return existing;
        var created = Registry.CurrentUser.CreateSubKey(path);
        Files.OnRollback(delegate { RemoveEmpty(path); });
        return created;
    }

    static void Write(string path, string name, string value)
    {
        using (var key = OpenForWrite(path))
        {
            if (key == null) return;
            var before = key.GetValue(name, null, RegistryValueOptions.DoNotExpandEnvironmentNames);
            if (removing)
            {
                if (value != before as string) return;
                var kind = key.GetValueKind(name);
                key.DeleteValue(name, false);
                Files.OnRollback(delegate {
                    using (var saved = Registry.CurrentUser.CreateSubKey(path))
                    {
                        var current = saved.GetValue(name, null, RegistryValueOptions.DoNotExpandEnvironmentNames);
                        if (current == null) saved.SetValue(name, value, kind);
                        else if (current as string != value) throw new IOException("注册项已更改，请检查 " + path);
                    }
                });
                return;
            }
            if (before != null)
            {
                if (value != before as string) throw new IOException("注册项已由其他程序使用，请检查 " + path);
                return;
            }
            key.SetValue(name, value);
            Files.OnRollback(delegate {
                using (var saved = Registry.CurrentUser.OpenSubKey(path, true))
                    if (saved != null && saved.GetValue(name, null, RegistryValueOptions.DoNotExpandEnvironmentNames) as string == value)
                        saved.DeleteValue(name, false);
            });
        }
    }

    static void RemoveEmpty(string path)
    {
        using (var key = Registry.CurrentUser.OpenSubKey(path))
            if (key == null || key.ValueCount != 0 || key.SubKeyCount != 0) return;
        Registry.CurrentUser.DeleteSubKey(path, false);
    }

    static void Register()
    {
        Write(Caps, "ApplicationName", "Posta");
        Write(Caps, "ApplicationDescription", "Posta 桌面邮件");
        Write(Caps + @"\FileAssociations", ".eml", "Posta.EML");
        Write(Caps + @"\URLAssociations", "mailto", "Posta.Mailto");
        Write(Registered, "Posta", Caps);
        foreach (var kind in new [] { "Posta.EML", "Posta.Mailto" })
        {
            Write(Classes + kind, "", "Posta 邮件");
            Write(Classes + kind + @"\shell\open\command", "", "\"" + Files.App + "\" \"%1\"");
        }
        Write(Classes + "Posta.Mailto", "URL Protocol", "");
        Write(Classes + @".eml\OpenWithProgids", "Posta.EML", "");
        Write(Classes + @"AppUserModelId\Posta.Desktop", "DisplayName", "Posta");
        Write(Product, "DisplayName", "Posta");
        Write(Product, "DisplayVersion", "0.1.0");
        Write(Product, "DisplayIcon", Files.App);
        Write(Product, "InstallLocation", Install);
        Write(Product, "UninstallString", "\"" + Files.Uninstaller + "\"");
        dynamic shell = Activator.CreateInstance(Type.GetTypeFromProgID("WScript.Shell"));
        dynamic link = shell.CreateShortcut(Shortcut);
        if (removing)
        {
            if (File.Exists(Shortcut) && String.Equals(link.TargetPath, Files.App, StringComparison.OrdinalIgnoreCase))
            {
                var contents = File.ReadAllBytes(Shortcut);
                File.Delete(Shortcut);
                Files.OnRollback(delegate {
                    using (var output = new FileStream(Shortcut, FileMode.CreateNew, FileAccess.Write))
                        output.Write(contents, 0, contents.Length);
                });
            }
            foreach (var kind in new [] { "Posta.EML", "Posta.Mailto" })
                foreach (var part in new [] { @"\shell\open\command", @"\shell\open", @"\shell", "" })
                    RemoveEmpty(Classes + kind + part);
            foreach (var part in new [] { Caps + @"\FileAssociations", Caps + @"\URLAssociations", Caps,
                Classes + @"AppUserModelId\Posta.Desktop", Product })
                RemoveEmpty(part);
        }
        else if (!File.Exists(Shortcut))
        {
            link.TargetPath = Files.App;
            link.WorkingDirectory = Install;
            Files.OnRollback(delegate { File.Delete(Shortcut); });
            link.Save();
        }
        else if (!String.Equals(link.TargetPath, Files.App, StringComparison.OrdinalIgnoreCase))
            throw new IOException("开始菜单存在同名快捷方式。");
    }

#if REMOVE
    static bool Remove()
    {
        if (!String.Equals(Application.ExecutablePath, Files.Uninstaller, StringComparison.OrdinalIgnoreCase))
            throw new IOException("请从 Windows 已安装的应用中卸载 Posta。");
        var choice = MessageBox.Show("卸载 Posta 时保留本机邮件、设置和凭据？\n选择“否”会永久删除这些本机数据。", "卸载 Posta",
            MessageBoxButtons.YesNoCancel, MessageBoxIcon.Question, MessageBoxDefaultButton.Button1);
        if (choice == DialogResult.Cancel) return false;
        var temp = Path.Combine(Local, "Temp");
        CheckPath(temp);
        Files.Remove(temp, Unregister, choice == DialogResult.No ? (Action<string>)ClearData : null);
        return true;
    }

    static void ClearData(string executable)
    {
        using (var process = Process.Start(new ProcessStartInfo(executable, "--remove-local-data") { UseShellExecute = false }))
        {
            process.WaitForExit();
            if (process.ExitCode != 0) throw new IOException("清理已取消或未完成。请先处理发件箱中的待发邮件，退出 Posta 后重试。");
        }
    }

    static void Unregister()
    {
        removing = true;
        var entry = Read(Run, "Posta");
        if (entry == "\"" + Files.App + "\"" || entry == "\"" + Files.App + "\" --tray")
            Write(Run, "Posta", entry);
        Register();
    }
#else
    static void Payload(string name, string destination)
    {
        using (var input = Assembly.GetExecutingAssembly().GetManifestResourceStream(name))
        {
            if (input == null || input.Length < 4096 || input.ReadByte() != 77 || input.ReadByte() != 90)
                throw new InvalidDataException("安装资源无效");
            using (var reader = new BinaryReader(input, System.Text.Encoding.UTF8, true))
            {
                input.Position = 60;
                input.Position = reader.ReadUInt32();
                if (reader.ReadUInt32() != 0x4550 || reader.ReadUInt16() != 0x8664)
                    throw new InvalidDataException("安装资源架构无效");
            }
            if (destination == null) return;
            input.Position = 0;
            using (var output = new FileStream(destination, FileMode.CreateNew, FileAccess.Write))
                input.CopyTo(output);
        }
    }
#endif

    // Keep the handle alive across the confirmation and any cleanup subprocess.
    static System.Threading.Mutex ReserveSession()
    {
        bool created;
        var session = new System.Threading.Mutex(true, @"Local\Posta.Desktop", out created);
        if (created) return session;
        session.Dispose();
        throw new IOException("请先彻底退出 Posta，并等待其他安装或卸载操作完成。");
    }

    static bool ChangeInstallation()
    {
        CheckPath(Path.Combine(Local, "Programs"));
        CheckPath(Install);
        CheckPath(Files.App);
        CheckPath(Files.Uninstaller);
        CheckPath(Shortcut);
        var registered = Read(Product, "InstallLocation");
        if (!String.Equals(registered, Install, StringComparison.OrdinalIgnoreCase)
            && (registered != null || File.Exists(Files.App) || File.Exists(Files.Uninstaller)))
            throw new IOException("安装位置存在其他程序，请核对 " + Install);
        if (Process.GetProcessesByName("posta").Length != 0) throw new IOException("请先彻底退出 Posta。");
#if REMOVE
        if (!Remove()) return false;
#else
        if (MessageBox.Show("为当前用户安装 Posta？\n" + Install + "\n将添加开始菜单快捷方式和邮件关联选项。", "安装 Posta",
            MessageBoxButtons.OKCancel, MessageBoxIcon.Question) != DialogResult.OK) return false;
        Files.Install(Payload, Register);
#endif
        SHChangeNotify(0x08000000, 0, IntPtr.Zero, IntPtr.Zero);
        return true;
    }

    [STAThread]
    static int Main(string[] args)
    {
        bool verify = args.Length == 1 && args[0] == "/verify";
        try
        {
#if !REMOVE
            if (verify)
            {
                Payload("posta.exe", null);
                Payload("Uninstall.exe", null);
                return 0;
            }
#endif
            if (args.Length != 0) return 2;
            if (String.IsNullOrEmpty(Local) || !Path.IsPathRooted(Local)) return 1;
            using (var session = ReserveSession())
            {
                try
                {
                    if (!ChangeInstallation()) return 0;
                }
                finally
                {
                    session.ReleaseMutex();
                }
            }
#if REMOVE
            MessageBox.Show("已卸载 Posta。", "Posta");
#else
            MessageBox.Show("安装完成。可在 Windows 默认应用中选择邮件关联。", "Posta");
#endif
            return 0;
        }
        catch (Exception error)
        {
            if (!verify) MessageBox.Show(error.Message, "Posta", MessageBoxButtons.OK, MessageBoxIcon.Error);
            return 1;
        }
    }
}
