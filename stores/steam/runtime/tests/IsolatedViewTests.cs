using System.Diagnostics;
using System.Reflection;
using System.Text.Json;

// A Flatpak's sandbox for the core, built here with bwrap: an empty root in memory, and each
// folder mounted at its own path. The child is the core's own check.
internal static class IsolatedViewTests
{
    private static readonly JsonSerializerOptions Camel = new() { PropertyNamingPolicy = JsonNamingPolicy.CamelCase };

    public static void VerifyChild(string path, string root, string home, string stray, string rulesJson)
    {
        NativeReferencePlan plan = NativeReferencePlan.Load(path, root, home);
        string prefix = plan.CompatDataPath!, save = plan.SaveRoots[0].Source;
        if (stray != "-")
        {
            // The core running as this user can still lift the mode; the next check must see it.
            string folder = Path.GetDirectoryName(stray)!;
            bool refused = false;
            try { File.WriteAllText(stray, "stray"); } catch (UnauthorizedAccessException) { refused = true; }
            if (!refused) throw new Exception("A write beside the save folders did not fail");
            File.SetUnixFileMode(folder, UnixFileMode.UserRead | UnixFileMode.UserWrite | UnixFileMode.UserExecute);
            File.WriteAllText(stray, "stray");
            File.SetUnixFileMode(folder, UnixFileMode.UserRead | UnixFileMode.UserExecute);
            plan.Verify();
        }
        List<CloudLocalRule> rules = JsonSerializer.Deserialize<List<CloudLocalRule>>(rulesJson, Camel)!;
        plan.RequireShown(rules);
        // Steam names the save folder through its own library and Wine's old folder names.
        string user = "pfx/drive_c/users/steamuser/";
        foreach (string named in new[] { "My Documents/Game", "Documents/Game" })
            CloudMapping.VerifyCorePaths(new(123, plan.SteamId, plan.ContentPath, plan.Home, "proton", prefix), rules[..1],
                (_, _) => CloudPaths.NormalizeProtonSelfAlias(plan.Real(Path.Combine(plan.CoreCompatDataPath!, user + named)), prefix));
        if (plan.Real(plan.CoreContentPath) != plan.ContentPath) throw new Exception("The game's second path was not translated");
        File.WriteAllText(Path.Combine(save, "new.sav"), "progress");
        Console.WriteLine("isolated_view_verified");
    }

    public static int Run()
    {
        string temp = Path.Combine(Path.GetTempPath(), "mygs-isolated-tests-" + Guid.NewGuid().ToString("N"));
        string root = Path.Combine(temp, "runtime"), home = Path.Combine(temp, "home"), content = Path.Combine(temp, "library/Game");
        string prefix = Path.Combine(temp, "prefix"), user = Path.Combine(prefix, "drive_c/users/steamuser");
        string save = Path.Combine(user, "Documents/Game"), other = Path.Combine(user, "Saved Games/Other");
        string core = Path.Combine(root, "steamapps/common/Game"), corePrefix = Path.Combine(root, "steamapps/compatdata/123");
        string fingerprint = new('b', 64), stage = Path.Combine(root, ".mygs-references", fingerprint), path = Path.Combine(stage, "plan.json");
        foreach (string directory in new[] { stage, Path.Combine(home, ".steam"), content, save, other,
            Path.GetDirectoryName(core)!, Path.GetDirectoryName(corePrefix)! })
            Directory.CreateDirectory(directory, UnixFileMode.UserRead | UnixFileMode.UserWrite | UnixFileMode.UserExecute);
        Directory.CreateSymbolicLink(Path.Combine(prefix, "pfx"), ".");
        Directory.CreateSymbolicLink(core, content);
        Directory.CreateSymbolicLink(corePrefix, prefix);
        File.WriteAllText(Path.Combine(prefix, "system.reg"), "the player's own");
        File.WriteAllText(Path.Combine(save, "old.sav"), "progress");
        string pfx = Path.Combine(prefix, "pfx"), alias = Path.Combine(user, "My Documents");
        string[] folders = [prefix, Path.Combine(prefix, "drive_c"), Path.Combine(prefix, "drive_c/users"), user, Path.Combine(user, "Documents")];
        IsolatedLink[] links = [new(pfx, "."), new(alias, "./Documents")];
        NativeReferencePlan plan = new(123, "76561198000000000", home, root, content, prefix, core, corePrefix,
            [new(save, Path.Combine(corePrefix, "drive_c/users/steamuser/Documents/Game"))], fingerprint,
            new[] { root, home, content, prefix, save }.Select(item => {
                CloudDirectoryIdentity identity = CloudPaths.DirectoryIdentity(item);
                return new NativeReferenceIdentity(item, identity.Device, identity.Inode);
            }).ToArray(), Isolated: new(folders, links));
        CloudLocalRule[] rules = [new("auto-0", save, "*", true, "WinMyDocuments", "Game")];
        int passed = 0;
        try
        {
            void Check(string label, bool expected, string? hide = null, string[]? extra = null, NativeReferencePlan? with = null,
                IsolatedLink[]? made = null, string stray = "-", CloudLocalRule[]? live = null, string mode = "0500", bool savesReadOnly = false,
                string[]? over = null)
            {
                File.WriteAllText(path, JsonSerializer.Serialize(with ?? plan, Camel));
                File.SetUnixFileMode(path, UnixFileMode.UserRead | UnixFileMode.UserWrite);
                ProcessStartInfo start = new("/usr/bin/bwrap") { RedirectStandardOutput = true, RedirectStandardError = true };
                void Add(params string[] args) { foreach (string arg in args) start.ArgumentList.Add(arg); }
                void Mount(string kind, string folder) { if (folder != hide) Add(kind, folder, folder); }
                Add("--tmpfs", "/", "--proc", "/proc", "--dev", "/dev");
                foreach (string system in new[] { "/usr", "/etc", "/lib", "/lib64", "/bin" })
                    if (new DirectoryInfo(system).LinkTarget is string link) Add("--symlink", link, system);
                    else if (Directory.Exists(system)) Add("--ro-bind", system, system);
                Add("--dir", "/tmp", "--setenv", "TMPDIR", "/tmp");
                string program = Path.GetDirectoryName(Environment.ProcessPath)!, tests = AppContext.BaseDirectory.TrimEnd('/');
                Add("--ro-bind", program, program, "--ro-bind", tests, tests);
                foreach (string folder in folders) Add("--dir", folder);
                Mount("--bind", root); Mount("--bind", Path.Combine(home, ".steam")); Mount("--ro-bind", content);
                Mount(savesReadOnly ? "--ro-bind" : "--bind", save);
                foreach (IsolatedLink link in made ?? links) Add("--symlink", link.Target, link.Path);
                if (extra != null) Add(extra);
                foreach (string folder in folders.Append(home)) Add("--chmod", mode, folder);
                if (over != null) Add(over); // After the modes, which would otherwise change the folder on disk.
                Add("--", Environment.ProcessPath!);
                if (Path.GetFileName(Environment.ProcessPath) == "dotnet") Add(Assembly.GetExecutingAssembly().Location);
                Add("--verify-isolated", path, root, home, stray, JsonSerializer.Serialize(live ?? rules, Camel));
                using Process child = Process.Start(start)!;
                Task<string> output = child.StandardOutput.ReadToEndAsync(), error = child.StandardError.ReadToEndAsync();
                if (!child.WaitForExit(20_000)) { child.Kill(entireProcessTree: true); throw new Exception(label + ": timed out"); }
                // A refusal must be the core's own, never a sandbox that did not start.
                if (expected ? !output.Result.Contains("isolated_view_verified") : child.ExitCode == 0 || !error.Result.Contains("cloud_"))
                    throw new Exception(label + ": " + output.Result + error.Result);
                Console.WriteLine("PASS " + label); passed++;
            }
            Check("an isolated view shows only the save folder and the game's files", true);
            if (File.ReadAllText(Path.Combine(prefix, "system.reg")) != "the player's own" || !File.Exists(Path.Combine(save, "new.sav")))
                throw new Exception("The isolated core changed the prefix or did not write the save");
            Check("a save folder that is not mounted is refused, not read as empty", false, hide: save, extra: ["--dir", save]);
            Check("a read-only save folder is refused", false, savesReadOnly: true);
            Check("the real prefix must not be visible", false, over: ["--bind", prefix, prefix]);
            Check("the real prefix must not be visible read-only either", false, over: ["--ro-bind", prefix, prefix]);
            Check("no other folder of the prefix may be mounted", false, extra: ["--bind", other, other]);
            Check("the game's files must be read-only", false, extra: ["--bind", content, content]);
            Check("the game's files must be there", false, hide: content, extra: ["--dir", content]);
            Check("a link the host did not plan is refused", false, made: [.. links, new(Path.Combine(prefix, "extra"), "drive_c")]);
            Check("a planned link that leads elsewhere is refused", false, made: [links[0], new(alias, "../steamuser/Documents")]);
            Check("a missing link is refused", false, made: [links[0]]);
            IsolatedLink outside = new(alias, "/tmp");
            Check("even a planned link may only be one that Wine makes", false, made: [links[0], outside],
                with: plan with { Isolated = new(folders, [links[0], outside]) });
            Check("folders the core could write to are refused", false, mode: "0700");
            Check("a file the core left beside the save folders is found", false, stray: Path.Combine(user, "Documents/lost.sav"));
            Check("a rule for a folder that is not shown is refused", false,
                live: [.. rules, new("auto-1", other, "*", true, "WinSavedGames", "Other")]);
            Check("a Steam folder outside its root is refused", false, live: [.. rules, new("api", other, "*", true)]);
            Directory.Delete(core); Directory.CreateSymbolicLink(core, prefix);
            Check("the game's second path must lead to the game", false);
            return passed;
        }
        finally { Directory.Delete(temp, recursive: true); }
    }
}
