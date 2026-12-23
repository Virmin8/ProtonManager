// Proton Manager's add-on for SCSKiller's window, loaded as a .NET startup hook when Proton Manager
// starts SCSKiller (DOTNET_STARTUP_HOOKS). SCSKiller's window can't be asked by another program to
// compile a game on Linux; this lets Proton Manager do it through SCSKiller's own "Compile now" (what
// its driver-update notification's button runs): the games go into SCSKiller's queue, the queue
// starts and its Queue page shows them.
//
// It listens on $XDG_RUNTIME_DIR/proton-manager/scskiller.sock (owner only), one line per connection:
//   ping                  -> "ok <SCSKiller's version>"
//   compile <id>|<id>|... -> "ok" or "error <why>"
//   queue                 -> "ok <json>": {"running":bool,"items":[{"id","stage","done","total","failed"}]}
//   stop                  -> "ok": the queue stops as its Stop button stops it (the game compiling finishes cleanly)
// It does nothing in any other program, and never lets an error of its own reach SCSKiller.

using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Net.Sockets;
using System.Reflection;
using System.Text;
using System.Text.Json;
using System.Threading;

internal class StartupHook
{
    public static void Initialize()
    {
        try
        {
            if (Assembly.GetEntryAssembly()?.GetName().Name != "SCSKiller.Ui") return;
            new Thread(Run) { IsBackground = true, Name = "Proton Manager add-on" }.Start();
        }
        catch
        {
            // never SCSKiller's problem
        }
    }

    static string? _version;
    static object? _ui, _core;
    static MethodInfo? _tryEnqueue, _compileNow, _stopQueue;
    static PropertyInfo? _queue, _queueRunning;

    static Type? Find(string name) =>
        AppDomain.CurrentDomain.GetAssemblies().Select(a => { try { return a.GetType(name); } catch { return null; } }).FirstOrDefault(t => t != null);

    static void Run()
    {
        try
        {
            // the window sets Host.Ui and Host.Core while it starts
            PropertyInfo? uiProp = null;
            for (var i = 0; ; i++)
            {
                var host = Find("SCSKiller.Ui.Models.Host");
                uiProp = host?.GetProperty("Ui", BindingFlags.Public | BindingFlags.Static);
                _ui = uiProp?.GetValue(null);
                var coreProp = host?.GetProperty("Core", BindingFlags.Public | BindingFlags.Static);
                var core = coreProp?.GetValue(null);
                if (coreProp != null)
                {
                    _core = core;
                    _queue = coreProp.PropertyType.GetProperty("Queue");
                    _queueRunning = coreProp.PropertyType.GetProperty("QueueRunning");
                    _stopQueue = coreProp.PropertyType.GetMethod("StopQueue", Type.EmptyTypes);
                }
                var activation = Find("SCSKiller.Ui.Activation");
                _compileNow = activation?.GetMethod("CompileNow", BindingFlags.Static | BindingFlags.Public | BindingFlags.NonPublic, null, new[] { typeof(IEnumerable<string>) }, null);
                if (_ui != null && core != null && _compileNow != null) break;
                if (i == 300)
                {
                    Log(activation != null && _compileNow == null
                        ? "SCSKiller no longer has Activation.CompileNow: this add-on needs an update"
                        : "SCSKiller's window didn't start within 5 minutes");
                    return;
                }
                Thread.Sleep(1000);
            }
            _tryEnqueue = uiProp!.PropertyType.GetMethod("TryEnqueue", new[] { typeof(Action) });
            if (_tryEnqueue == null)
            {
                Log("SCSKiller no longer has IUiThread.TryEnqueue: this add-on needs an update");
                return;
            }
            var entry = Assembly.GetEntryAssembly();
            _version = entry?.GetCustomAttribute<AssemblyInformationalVersionAttribute>()?.InformationalVersion?.Split('+')[0] ?? entry?.GetName().Version?.ToString();
            Serve();
        }
        catch (Exception e)
        {
            Log(e.ToString());
        }
    }

    static void Serve()
    {
        var runtime = Environment.GetEnvironmentVariable("XDG_RUNTIME_DIR");
        if (string.IsNullOrEmpty(runtime)) runtime = $"/run/user/{Environment.GetEnvironmentVariable("UID") ?? "0"}";
        var dir = Path.Combine(runtime, "proton-manager");
        Directory.CreateDirectory(dir);
        File.SetUnixFileMode(dir, UnixFileMode.UserRead | UnixFileMode.UserWrite | UnixFileMode.UserExecute);
        var path = Path.Combine(dir, "scskiller.sock");
        if (File.Exists(path)) File.Delete(path);
        var listener = new Socket(AddressFamily.Unix, SocketType.Stream, ProtocolType.Unspecified);
        listener.Bind(new UnixDomainSocketEndPoint(path));
        File.SetUnixFileMode(path, UnixFileMode.UserRead | UnixFileMode.UserWrite);
        listener.Listen(4);
        while (true)
        {
            var client = listener.Accept();
            new Thread(() => Handle(client)) { IsBackground = true }.Start();
        }
    }

    static void Handle(Socket client)
    {
        try
        {
            using var stream = new NetworkStream(client, ownsSocket: true);
            client.ReceiveTimeout = 3000;
            using var reader = new StreamReader(stream, Encoding.UTF8);
            var line = reader.ReadLine() ?? "";
            if (line.Length > 64 * 1024) line = "";
            var reply = Answer(line.Trim());
            var bytes = Encoding.UTF8.GetBytes(reply + "\n");
            stream.Write(bytes, 0, bytes.Length);
        }
        catch (Exception e)
        {
            Log(e.Message);
        }
    }

    static string Answer(string line)
    {
        if (line == "ping") return $"ok {_version}";
        if (line.StartsWith("compile ", StringComparison.Ordinal))
        {
            var ids = line.Substring(8).Split('|', StringSplitOptions.RemoveEmptyEntries | StringSplitOptions.TrimEntries);
            if (ids.Length == 0) return "error no games named";
            Action run = () =>
            {
                try { _compileNow!.Invoke(null, new object[] { ids }); }
                catch (Exception e) { Log("compile: " + (e.InnerException ?? e).Message); }
            };
            var taken = _tryEnqueue!.Invoke(_ui, new object[] { run });
            return taken is false ? "error SCSKiller's window didn't take it" : "ok";
        }
        if (line == "queue")
        {
            if (_queue?.GetValue(_core) is not System.Collections.IEnumerable items) return "error SCSKiller's queue can't be read";
            var list = new List<Dictionary<string, object?>>();
            foreach (var q in items)
            {
                var t = q.GetType();
                if (t.GetProperty("PlanCheck")?.GetValue(q) is true) continue;   // its own plan checks, not compiles
                var p = t.GetProperty("Progress")?.GetValue(q);
                long Num(string name) => p?.GetType().GetProperty(name)?.GetValue(p) is long n ? n : 0;
                list.Add(new Dictionary<string, object?>
                {
                    ["id"] = t.GetProperty("GameId")?.GetValue(q)?.ToString(),
                    ["stage"] = t.GetProperty("Stage")?.GetValue(q)?.ToString(),
                    ["done"] = Num("Done"),
                    ["total"] = Num("Total"),
                    ["failed"] = Num("Failed"),
                });
            }
            var running = _queueRunning?.GetValue(_core) is true;
            return "ok " + JsonSerializer.Serialize(new Dictionary<string, object?> { ["running"] = running, ["items"] = list });
        }
        if (line == "stop")
        {
            if (_stopQueue == null) return "error SCSKiller's queue can't be stopped from here";
            Action run = () =>
            {
                try { _stopQueue.Invoke(_core, null); }
                catch (Exception e) { Log("stop: " + (e.InnerException ?? e).Message); }
            };
            return _tryEnqueue!.Invoke(_ui, new object[] { run }) is false ? "error SCSKiller's window didn't take it" : "ok";
        }
        return "error unknown request";
    }

    static void Log(string text)
    {
        try
        {
            var home = Environment.GetEnvironmentVariable("HOME") ?? "";
            var dir = Path.Combine(home, ".cache", "proton-manager");
            Directory.CreateDirectory(dir);
            File.AppendAllText(Path.Combine(dir, "scskiller-hook.log"), $"{DateTime.Now:yyyy-MM-dd HH:mm:ss} {text}\n");
        }
        catch
        {
        }
    }
}
