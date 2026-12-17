using Microsoft.Win32;
using System;
using System.Diagnostics;
using System.Collections.Generic;
using System.IO;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Windows.Forms;

internal static class Setup
{
    static readonly string Local = Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData);
    static readonly string Install = Path.Combine(Local, "Programs", "Posta");
    static readonly string App = Path.Combine(Install, "posta.exe");
    static readonly string Uninstaller = Path.Combine(Install, "Uninstall.exe");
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

    static readonly Stack<Action> Rollback = new Stack<Action>();
    static bool removing = false;

    static string Read(string path, string name)
    {
        using (var key = Registry.CurrentUser.OpenSubKey(path))
            return key == null ? null : key.GetValue(name) as string;
    }

    static void Write(string path, string name, string value)
    {
        using (var key = removing ? Registry.CurrentUser.OpenSubKey(path, true) : Registry.CurrentUser.CreateSubKey(path))
        {
            if (key == null) return;
            var before = key.GetValue(name, null, RegistryValueOptions.DoNotExpandEnvironmentNames);
            if (removing)
            {
                if (value == before as string) key.DeleteValue(name, false);
                return;
            }
            if (before != null)
            {
                if (value != before as string) throw new IOException("注册项已由其他程序使用，请检查 " + path);
                return;
            }
            key.SetValue(name, value);
            Rollback.Push(delegate {
                using (var saved = Registry.CurrentUser.OpenSubKey(path, true))
                    if (saved != null && saved.GetValue(name) as string == value) saved.DeleteValue(name, false);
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
            Write(Classes + kind + @"\shell\open\command", "", "\"" + App + "\" \"%1\"");
        }
        Write(Classes + "Posta.Mailto", "URL Protocol", "");
        Write(Classes + @".eml\OpenWithProgids", "Posta.EML", "");
        Write(Classes + @"AppUserModelId\Posta.Desktop", "DisplayName", "Posta");
        Write(Product, "DisplayName", "Posta");
        Write(Product, "DisplayVersion", "0.1.0");
        Write(Product, "DisplayIcon", App);
        Write(Product, "InstallLocation", Install);
        Write(Product, "UninstallString", "\"" + Uninstaller + "\"");
        dynamic shell = Activator.CreateInstance(Type.GetTypeFromProgID("WScript.Shell"));
        dynamic link = shell.CreateShortcut(Shortcut);
        if (removing)
        {
            if (File.Exists(Shortcut) && String.Equals(link.TargetPath, App, StringComparison.OrdinalIgnoreCase))
                File.Delete(Shortcut);
            foreach (var kind in new [] { "Posta.EML", "Posta.Mailto" })
                foreach (var part in new [] { @"\shell\open\command", @"\shell\open", @"\shell", "" })
                    RemoveEmpty(Classes + kind + part);
            foreach (var part in new [] { Caps + @"\FileAssociations", Caps + @"\URLAssociations", Caps,
                Classes + @"AppUserModelId\Posta.Desktop", Product })
                RemoveEmpty(part);
        }
        else if (!File.Exists(Shortcut))
        {
            link.TargetPath = App;
            link.WorkingDirectory = Install;
            link.Save();
            Rollback.Push(delegate { File.Delete(Shortcut); });
        }
        else if (!String.Equals(link.TargetPath, App, StringComparison.OrdinalIgnoreCase))
            throw new IOException("开始菜单存在同名快捷方式。");
        SHChangeNotify(0x08000000, 0, IntPtr.Zero, IntPtr.Zero);
    }

#if REMOVE
    static bool Remove()
    {
        if (!String.Equals(Application.ExecutablePath, Uninstaller, StringComparison.OrdinalIgnoreCase))
            throw new IOException("请从 Windows 已安装的应用中卸载 Posta。");
        var choice = MessageBox.Show("卸载 Posta 时保留本机邮件、设置和凭据？\n选择“否”会永久删除这些本机数据。", "卸载 Posta",
            MessageBoxButtons.YesNoCancel, MessageBoxIcon.Question, MessageBoxDefaultButton.Button1);
        if (choice == DialogResult.Cancel) return false;
        if (choice == DialogResult.No)
        {
            using (var process = Process.Start(new ProcessStartInfo(App, "--remove-local-data") { UseShellExecute = false }))
            {
                process.WaitForExit();
                if (process.ExitCode != 0) throw new IOException("清理已取消或未完成。请先处理发件箱中的待发邮件，退出 Posta 后重试。");
            }
        }
        using (var key = Registry.CurrentUser.OpenSubKey(Run, true))
        {
            string entry = key == null ? null : key.GetValue("Posta") as string;
            if (entry == "\"" + App + "\"" || entry == "\"" + App + "\" --tray")
                key.DeleteValue("Posta", false);
        }
        File.Delete(App);
        removing = true;
        Register();
        // Windows holds the image until process exit. Move it to a unique temporary name.
        var temp = Path.Combine(Path.GetTempPath(), "Posta-" + Guid.NewGuid().ToString("N") + ".tmp");
        File.Move(Uninstaller, temp);
        if (Directory.GetFileSystemEntries(Install).Length == 0) Directory.Delete(Install);
        return true;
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

    static void InstallFiles()
    {
        Directory.CreateDirectory(Install);
        var files = new [] { App, Uninstaller };
        string suffix = "." + Guid.NewGuid().ToString("N");
        int replaced = 0;
        bool complete = false;
        try
        {
            foreach (var file in files) Payload(Path.GetFileName(file), file + suffix);
            foreach (var file in files)
            {
                if (File.Exists(file)) File.Replace(file + suffix, file, file + suffix + ".old");
                else File.Move(file + suffix, file);
                replaced++;
            }
            Register();
            complete = true;
        }
        finally
        {
            if (!complete)
                while (Rollback.Count != 0) Rollback.Pop()();
            for (int i = 0; i < files.Length; i++)
            {
                var temp = files[i] + suffix;
                File.Delete(temp);
                if (!complete && i < replaced)
                {
                    if (File.Exists(temp + ".old")) File.Replace(temp + ".old", files[i], null);
                    else File.Delete(files[i]);
                }
                if (complete) File.Delete(temp + ".old");
            }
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
        CheckPath(App);
        CheckPath(Uninstaller);
        CheckPath(Shortcut);
        var registered = Read(Product, "InstallLocation");
        if (!String.Equals(registered, Install, StringComparison.OrdinalIgnoreCase)
            && (registered != null || File.Exists(App) || File.Exists(Uninstaller)))
            throw new IOException("安装位置存在其他程序，请核对 " + Install);
        if (Process.GetProcessesByName("posta").Length != 0) throw new IOException("请先彻底退出 Posta。");
#if REMOVE
        return Remove();
#else
        if (MessageBox.Show("为当前用户安装 Posta？\n" + Install + "\n将添加开始菜单快捷方式和邮件关联选项。", "安装 Posta",
            MessageBoxButtons.OKCancel, MessageBoxIcon.Question) != DialogResult.OK) return false;
        InstallFiles();
        return true;
#endif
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
