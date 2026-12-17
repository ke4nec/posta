using System;
using System.Collections.Generic;
using System.IO;

internal sealed class Installation
{
    readonly string directory;
    internal readonly string App;
    internal readonly string Uninstaller;
    readonly Stack<Action> rollback = new Stack<Action>();
    readonly Stack<Action> cleanup = new Stack<Action>();

    internal Installation(string directory)
    {
        this.directory = directory;
        App = Path.Combine(directory, "posta.exe");
        Uninstaller = Path.Combine(directory, "Uninstall.exe");
    }

    internal void OnRollback(Action undo)
    {
        rollback.Push(undo);
    }

    static void Drain(Stack<Action> actions, List<string> failures)
    {
        while (actions.Count != 0)
        {
            try { actions.Pop()(); }
            catch (Exception error) { failures.Add(error.Message); }
        }
    }

    void Apply(Action change)
    {
        var failures = new List<string>();
        try
        {
            change();
        }
        catch (Exception error)
        {
            // Keep each backup until its own restore succeeds.
            Drain(rollback, failures);
            cleanup.Clear();
            if (failures.Count == 0) throw;
            throw new IOException(error.Message + "\n部分更改未能恢复：\n" + String.Join("\n", failures), error);
        }
        rollback.Clear();
        Drain(cleanup, failures);
        if (failures.Count != 0)
            throw new IOException("操作已完成，以下文件未能清理：\n" + String.Join("\n", failures));
    }

    void Replace(string file, Action<string, string> payload)
    {
        string temp = file + "." + Guid.NewGuid().ToString("N");
        OnRollback(delegate { File.Delete(temp); });
        payload(Path.GetFileName(file), temp);
        if (File.Exists(file))
        {
            string backup = temp + ".old";
            File.Replace(temp, file, backup);
            OnRollback(delegate { File.Replace(backup, file, null); });
            cleanup.Push(delegate { File.Delete(backup); });
        }
        else
        {
            File.Move(temp, file);
            OnRollback(delegate { File.Delete(file); });
        }
    }

    void RemoveEmptyDirectory()
    {
        if (Directory.GetFileSystemEntries(directory).Length == 0) Directory.Delete(directory);
    }

    internal void Install(Action<string, string> payload, Action register)
    {
        Apply(delegate {
            if (!Directory.Exists(directory))
            {
                Directory.CreateDirectory(directory);
                OnRollback(RemoveEmptyDirectory);
            }
            Replace(App, payload);
            Replace(Uninstaller, payload);
            register();
        });
    }

    internal void Remove(string tempDirectory, Action unregister, Action<string> clearData)
    {
        Apply(delegate {
            // The running image can only be renamed on the same volume.
            Directory.CreateDirectory(tempDirectory);
            string retired = Path.Combine(tempDirectory, "Posta-" + Guid.NewGuid().ToString("N") + ".tmp");
            File.Move(Uninstaller, retired);
            OnRollback(delegate { File.Move(retired, Uninstaller); });
            unregister();
            if (File.Exists(App))
            {
                if ((File.GetAttributes(App) & FileAttributes.ReadOnly) != 0)
                    throw new IOException("请取消程序文件的只读属性后重试。");
                // Check that Windows will release the app before confirming data removal.
                string staged = App + "." + Guid.NewGuid().ToString("N") + ".exe";
                File.Move(App, staged);
                OnRollback(delegate { File.Move(staged, App); });
                if (clearData != null) clearData(staged);
                File.Delete(staged);
            }
            else if (clearData != null)
                throw new IOException("缺少 Posta 主程序，请重新安装后再清除本机数据。");
            cleanup.Push(RemoveEmptyDirectory);
        });
    }
}
