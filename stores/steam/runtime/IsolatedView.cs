using System.Diagnostics.CodeAnalysis;

internal sealed record IsolatedLink(string Path, string Target);
/// <summary>What the host made in the sandbox's memory: the folders above the mounts, and the
/// links of the real prefix.</summary>
internal sealed record IsolatedPaths(IReadOnlyList<string> Folders, IReadOnlyList<IsolatedLink> Links);

/// <summary>The view a Flatpak gives the core. Its sandbox cannot show a prefix read-only with
/// writable save folders inside, so the prefix is not there at all: its path is a read-only
/// folder in memory that holds only the save folders, mounted from the disk. The core's second
/// paths are links to the real ones. The bwrap view never comes here.</summary>
internal sealed class IsolatedView(NativeReferencePlan plan, IsolatedPaths made)
{
    private readonly string prefix = plan.CompatDataPath ?? "", corePrefix = plan.CoreCompatDataPath ?? "";

    /// <summary>The real path of one Steam names through a planned link. Every other path comes
    /// back as it is, for the ordinary checks to judge.</summary>
    public string Real(string path)
    {
        foreach ((string link, string target) in SecondPaths())
            if (NativeReferencePlan.Within(path, link)) return target + path[link.Length..];
        return path;
    }

    /// <summary>A folder that is not mounted reads as one without saves. So every folder the
    /// game's rules name must be a planned save folder or lie in one.</summary>
    public void RequireShown(IEnumerable<CloudLocalRule> rules)
    {
        foreach (CloudLocalRule rule in rules)
            if (rule.Name == "api" ? !NativeReferencePlan.Within(rule.Root, plan.SteamRoot)
                : !plan.SaveRoots.Any(save => NativeReferencePlan.Within(rule.Root, save.Source))) Fail();
    }

    public void Verify(IReadOnlyList<NativeReferencePlan.Mount> mounts)
    {
        if (prefix == "" || corePrefix == "" || made.Folders == null || made.Links == null
            || made.Folders.Count > 1024 || made.Links.Count > 8) Fail();
        NativeReferencePlan.Mount Visible(string path)
        {
            ulong id = CloudPaths.DirectoryIdentity(path).MountId;
            return mounts.SingleOrDefault(mount => mount.Id == id) ?? throw new CloudFailure("cloud_setup_unavailable");
        }
        void Mounted(string path, bool readOnly)
        {
            NativeReferencePlan.Mount mount = Visible(path);
            if (mount.Path != path || mount.ReadOnly != readOnly) Fail();
        }

        // The real prefix and the core's real home are not there: memory stands in their place.
        string[] hidden = [prefix, plan.Home, Path.Combine(prefix, "pfx")];
        foreach (NativeReferenceIdentity expected in plan.Identities!)
        {
            bool inMemory = hidden.Contains(expected.Path);
            CloudDirectoryIdentity actual = CloudPaths.DirectoryIdentity(expected.Path);
            if ((actual.Device == expected.Device && actual.Inode == expected.Inode) == inMemory) Fail();
        }
        foreach (string path in new[] { prefix, plan.Home })
            if (Visible(path) is not { Type: "tmpfs" } memory || memory.Path == path) Fail();

        // Game files and software: read-only mounts at their own paths.
        string[] shown = [plan.ContentPath, .. (plan.Software ?? []).Select(item => item.SourcePath)];
        foreach (string path in shown) Mounted(path, readOnly: true);
        foreach ((string link, string target) in SecondPaths())
        {
            CloudPaths.CheckNoLinks(Path.GetDirectoryName(link)!);
            if (new DirectoryInfo(link).LinkTarget != target) Fail();
        }

        // Save folders: writable mounts at their own paths, inside the prefix. One inside another
        // comes with it.
        string[] sources = plan.SaveRoots.Select(save => save.Source).Distinct().ToArray();
        string[] saves = sources.Where(path => !sources.Any(other => other != path && NativeReferencePlan.Within(path, other))).ToArray();
        foreach (NativeReferenceSaveRoot save in plan.SaveRoots)
        {
            CloudPaths.CheckNoLinks(save.Source);
            if (save.Source == prefix || !NativeReferencePlan.Within(save.Source, prefix) || Real(save.Target) != save.Source
                || Visible(save.Source) is not { ReadOnly: false } mount || !saves.Contains(mount.Path)
                || !NativeReferencePlan.Within(save.Source, mount.Path)) Fail();
        }
        foreach (string path in saves) Mounted(path, readOnly: false);
        string steam = Path.Combine(plan.Home, ".steam");
        Mounted(steam, readOnly: false);

        // Nothing else is mounted at, in or over any of them.
        string[] planned = [.. shown, .. saves, steam];
        foreach (NativeReferencePlan.Mount mount in mounts)
            if (!planned.Contains(mount.Path) && planned.Append(prefix).Append(plan.Home).Any(root => NativeReferencePlan.Within(mount.Path, root))
                || mounts.Count(other => other.Path == mount.Path && planned.Contains(other.Path)) > 1) Fail();

        Unchanged(prefix, saves);
        Unchanged(plan.Home, [steam]);
    }

    // What the core wrote beside the mounts would be gone with the sandbox, so it must fail as it
    // does on a read-only prefix, and nothing may be there that the host did not make.
    private void Unchanged(string root, string[] mounted)
    {
        Queue<string> folders = new([root]);
        while (folders.TryDequeue(out string? folder))
        {
            if (!OperatingSystem.IsLinux() || (File.GetUnixFileMode(folder) & (UnixFileMode.UserWrite | UnixFileMode.GroupWrite | UnixFileMode.OtherWrite)) != 0) Fail();
            foreach (FileSystemInfo entry in new DirectoryInfo(folder).EnumerateFileSystemInfos())
            {
                if (entry.LinkTarget is string target)
                {
                    if (!made.Links.Contains(new(entry.FullName, target)) || !Known(entry.FullName, target)) Fail();
                }
                else if (entry is not DirectoryInfo) Fail();
                else if (!mounted.Contains(entry.FullName))
                {
                    if (!made.Folders.Contains(entry.FullName)) Fail();
                    folders.Enqueue(entry.FullName);
                }
            }
        }
        if (made.Links.Any(link => NativeReferencePlan.Within(link.Path, root) && new FileInfo(link.Path).LinkTarget != link.Target)) Fail();
    }

    private bool Known(string path, string target) => path == Path.Combine(prefix, "pfx") ? target == "."
        : CloudPaths.IsLegacyUserAlias(Path.Combine(CloudPaths.ProtonDrive(prefix), "users/steamuser"), path, target);

    private IEnumerable<(string Link, string Target)> SecondPaths() => (plan.Software ?? [])
        .Select(item => (item.CorePath, item.SourcePath)).Append((plan.CoreContentPath, plan.ContentPath)).Append((corePrefix, prefix));

    [DoesNotReturn]
    private static void Fail([System.Runtime.CompilerServices.CallerLineNumber] int line = 0)
    {
        Console.Error.WriteLine($"reference plan check failed at IsolatedView.cs:{line}");
        throw new CloudFailure("cloud_setup_unavailable");
    }
}
