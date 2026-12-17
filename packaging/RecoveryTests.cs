using System;
using System.IO;

internal static class RecoveryTests
{
    static void Check(bool ok, string message)
    {
        if (!ok) throw new InvalidOperationException(message);
    }

    static void Payload(string name, string file)
    {
        File.WriteAllText(file, "new " + name);
    }

    static void ExpectFailure(Action operation, params string[] messages)
    {
        try { operation(); }
        catch (IOException error)
        {
            foreach (var message in messages) Check(error.Message.Contains(message), error.Message);
            return;
        }
        throw new InvalidOperationException("expected failure");
    }

    static void Test(string root)
    {
        var directory = Path.Combine(root, "Posta");
        var temp = Path.Combine(root, "Temp");
        var files = new Installation(directory);
        Action conflict = delegate { throw new IOException("conflict"); };
        ExpectFailure(delegate { files.Install(Payload, conflict); }, "conflict");
        Check(!Directory.Exists(directory), "new installation left files");

        Directory.CreateDirectory(directory);
        File.WriteAllText(files.App, "old app");
        File.WriteAllText(files.Uninstaller, "old uninstaller");
        bool undone = false;
        ExpectFailure(delegate {
            files.Install(Payload, delegate {
                files.OnRollback(delegate { undone = true; });
                files.OnRollback(delegate { throw new IOException("undo failure"); });
                conflict();
            });
        }, "conflict", "undo failure");
        Check(undone, "rollback stopped at first failure");
        Check(File.ReadAllText(files.App) == "old app", "old app lost");
        Check(File.ReadAllText(files.Uninstaller) == "old uninstaller", "old uninstaller lost");
        Check(Directory.GetFiles(directory).Length == 2, "leftover backup");

        using (File.OpenRead(files.Uninstaller))
            ExpectFailure(delegate { files.Install(Payload, delegate { }); });
        Check(File.ReadAllText(files.App) == "old app", "partial upgrade");
        files.Install(Payload, delegate { });
        Check(File.ReadAllText(files.App) == "new posta.exe", "upgrade retry failed");
        Check(Directory.GetFiles(directory).Length == 2, "upgrade backup left behind");

        ExpectFailure(delegate { files.Remove(temp, conflict, delegate {
            throw new InvalidOperationException("early data removal");
        }); }, "conflict");
        Check(File.Exists(files.App) && File.Exists(files.Uninstaller), "unregister failure lost files");
        bool registered = true;
        Action unregister = delegate {
            registered = false;
            files.OnRollback(delegate { registered = true; });
        };
        ExpectFailure(delegate { files.Remove(temp, unregister, delegate { conflict(); }); }, "conflict");
        Check(registered && File.Exists(files.App) && File.Exists(files.Uninstaller), "cancelled cleanup lost installation");
        using (File.OpenRead(files.App))
            ExpectFailure(delegate {
                files.Remove(temp, unregister, delegate {
                    throw new InvalidOperationException("locked app must block data removal");
                });
            });
        Check(registered && File.Exists(files.App) && File.Exists(files.Uninstaller), "locked app lost uninstall entry");
        Check(Directory.GetFiles(temp).Length == 0, "retired files left after rollback");

        var other = Path.Combine(directory, "user.eml");
        File.WriteAllText(other, "user");
        files.Remove(temp, unregister, null);
        Check(!registered && !File.Exists(files.App) && !File.Exists(files.Uninstaller), "removal retry failed");
        Check(File.ReadAllText(other) == "user", "user data removed");
        File.Delete(other);
        files.Install(Payload, delegate { });
        bool cleared = false;
        files.Remove(temp, delegate { }, delegate(string exe) { cleared = File.ReadAllText(exe) == "new posta.exe"; });
        Check(cleared && !Directory.Exists(directory), "cleanup order");
    }

    static void Main()
    {
        var root = Path.Combine(AppDomain.CurrentDomain.BaseDirectory, "recovery-" + Guid.NewGuid().ToString("N"));
        Directory.CreateDirectory(root);
        try { Test(root); }
        finally { Directory.Delete(root, true); }
        Console.WriteLine("Installation recovery tests passed.");
    }
}
