using System.Diagnostics;
using Gizlet.Core;
using Gizlet.Core.Library;
using Gizlet.Core.Packages;
using Gizlet.Core.Profiles;
using Gizlet.Core.Store;

var root = Directory.CreateTempSubdirectory("overeaten-store-");
try
{
    using var http = new HttpClient();
    var target = WindowsTarget.Current;
    var layout = new DataLayout(root.FullName);
    var profiles = new ProfileStore(layout);
    var profile = profiles.Current("Playtest");
    var store = new StoreClient(http, target);
    var detail = await store.GizletAsync("github.com/gizlet/overeaten");
    var channel = args[0].Contains("-dev.") ? ReleaseChannel.Dev : ReleaseChannel.Stable;
    var offer = await store.InstallAsync(detail, channel);
    if (offer.Tag != args[0] || offer.Id != "io.gizlet.overeaten")
        throw new InvalidDataException($"Unexpected Store offer {offer.Id} {offer.Tag}");
    var package = await store.DownloadAsync(offer.Package!, layout.Downloads);
    var library = new AppLibrary(layout, target);
    var origin = new AppOrigin(offer.Repo, offer.RepositoryId, offer.Tag) { Channel = channel.Name() };
    var app = library.Install(package, origin, _ => false);
    var renderer = Environment.GetEnvironmentVariable("GIZLET_GL");
    if (renderer != null)
        foreach (var dll in Directory.GetFiles(renderer, "*.dll"))
            File.Copy(dll, Path.Combine(Path.GetDirectoryName(app.EntryPath)!, Path.GetFileName(dll)));
    var saves = profiles.SaveDirectory(profile.Id, app.Id);
    var capture = Path.Combine(saves, "dining.png");
    var start = AppLaunch.StartInfo(app, profile.Id, saves, "en");
    start.Environment["OVEREATEN_CAPTURE"] = capture;
    start.Environment["OVEREATEN_WINDOW"] = "640x480";
    using var process = Process.Start(start)!;
    if (!process.WaitForExit(TimeSpan.FromMinutes(2)))
    {
        process.Kill(true);
        throw new TimeoutException("Game did not finish rendering");
    }
    var frame = File.ReadAllBytes(capture);
    if (process.ExitCode != 0 || frame.Length < 16_384 || !frame.AsSpan(0, 4).SequenceEqual(new byte[] {137,80,78,71}))
        throw new InvalidDataException("The Store-installed game did not render a frame");
    Console.WriteLine($"Gizlet for Windows installed {app.Id} {offer.Tag} and rendered {frame.Length} PNG bytes.");
}
finally
{
    root.Delete(true);
}
