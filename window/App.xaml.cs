using System.Runtime.InteropServices;
using System.Windows;

namespace Vitreous;

public partial class App : Application
{
    Mutex? only_;

    protected override void OnStartup(StartupEventArgs e)
    {
        only_ = new Mutex(true, "Vitreous Window", out bool first);
        if (!first)
        {
            // This one was started by a click, so it may hand the front to the one that is open.
            var open = FindWindow(null, "Vitreous");
            ShowWindow(open, 9);  // SW_RESTORE
            SetForegroundWindow(open);
            Environment.Exit(0);
        }
        DockUi.DockTheme.GameFolder = null;
        base.OnStartup(e);
    }

    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern nint FindWindow(string? kind, string title);
    [DllImport("user32.dll")] static extern bool ShowWindow(nint window, int how);
    [DllImport("user32.dll")] static extern bool SetForegroundWindow(nint window);
}
