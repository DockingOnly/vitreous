using System.Diagnostics;
using System.IO;
using System.IO.Pipes;
using System.Runtime.InteropServices;
using System.Text;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Interop;
using System.Windows.Media;
using System.Windows.Media.Animation;
using System.Windows.Media.Imaging;
using DockUi;

namespace Vitreous;

/// <summary>Shows what is on the pump, and changes it. The player does the work: it hands on every
/// picture through a pipe, together with what was chosen, and takes a choice on its command line.</summary>
public partial class MainWindow : Window
{
    static readonly string Player = Path.Combine(AppContext.BaseDirectory, "vitreous.exe");

    static readonly Dictionary<string, string> Hints = new()
    {
        ["auto"] = "The eye while Claude works, gauges in games, trailers when you're away",
        ["eye"] = "Red while Claude works, amber when it needs you",
        ["monitor"] = "Live from Meniscus",
        ["trailers"] = "From your films. Click Trailers again for another one",
        ["file"] = "Drop any video or GIF on this window",
    };

    static readonly Dictionary<string, Color> Accents = new()
    {
        ["eye"] = Color.FromRgb(0xFF, 0x4A, 0x3D),
        ["monitor"] = Color.FromRgb(0x5C, 0xA8, 0xFF),
        ["trailers"] = Color.FromRgb(0xB9, 0x8C, 0xFF),
        ["file"] = Color.FromRgb(0x4F, 0xE0, 0xB0),
    };

    sealed record Picture(string Choice, string Scene, string Title, BitmapSource Image, BitmapSource Light);

    string choice_ = "", scene_ = "";
    readonly ManualResetEventSlim inSight_ = new(true);

    public MainWindow()
    {
        InitializeComponent();
        SourceInitialized += (_, _) =>
        {
            int round = 2;  // DWMWCP_ROUND
            _ = DwmSetWindowAttribute(new WindowInteropHelper(this).Handle, 33, ref round, sizeof(int));
        };
        StateChanged += (_, _) => { if (WindowState == WindowState.Minimized) inSight_.Reset(); else inSight_.Set(); };
        Tell(null);  // a second player ends at once, so it is safe to start one here
        new Thread(Watch) { IsBackground = true }.Start();
    }

    /// <summary>Follows the pump for as long as the window is open.</summary>
    void Watch()
    {
        while (true)
        {
            using var pipe = new NamedPipeClientStream(".", "Vitreous", PipeDirection.In);
            pipe.Connect();
            using var from = new BinaryReader(new BufferedStream(pipe, 1 << 18));
            try
            {
                while (true)
                {
                    inSight_.Wait();  // the player leaves out what nobody reads
                    var picture = Read(from);
                    Dispatcher.Invoke(() => Show(picture));
                }
            }
            catch (EndOfStreamException)
            {
                // The player has quit. Its pipe is back when it is.
            }
        }
    }

    static Picture Read(BinaryReader from)
    {
        string Text() => Encoding.UTF8.GetString(from.ReadBytes(from.ReadUInt16()));
        string choice = Text(), scene = Text(), title = Text();
        var jpeg = new MemoryStream(from.ReadBytes((int)from.ReadUInt32()));
        var image = BitmapFrame.Create(jpeg, BitmapCreateOptions.None, BitmapCacheOption.OnLoad);
        image.Freeze();
        var light = new TransformedBitmap(image, new ScaleTransform(0.025, 0.025));  // only its colours, no shapes
        light.Freeze();
        return new(Hints.ContainsKey(choice) ? choice : "file", scene, title, image, light);
    }

    void Show(Picture now)
    {
        Pump.ImageSource = now.Image;
        Light.Source = now.Light;
        Showing.Text = now.Title;
        if (now.Scene != scene_)
        {
            scene_ = now.Scene;
            DockTheme.SetAccent(Accents[scene_]);
        }
        if (now.Choice != choice_)
        {
            Glide(now.Choice);
            Caption.Text = now.Choice == "auto" ? "AUTOMATIC" : "NOW SHOWING";
            Hint.Text = Hints[now.Choice];
        }
    }

    void Glide(string choice)
    {
        bool first = choice_ == "";
        choice_ = choice;
        foreach (Button button in Choices.Children)
        {
            button.Foreground = (Brush)FindResource(button.Name == choice ? "Dock.Text" : "Dock.TextDim");
        }
        double width = Choices.ActualWidth / Choices.Children.Count;
        Thumb.Width = width;
        var to = new DoubleAnimation(Choices.Children.IndexOf((UIElement)FindName(choice)) * width, TimeSpan.FromSeconds(first ? 0 : 0.45))
        {
            EasingFunction = new BackEase { EasingMode = EasingMode.EaseOut, Amplitude = 0.35 },
        };
        Thumb.RenderTransform.BeginAnimation(TranslateTransform.XProperty, to);
        Thumb.BeginAnimation(OpacityProperty, new DoubleAnimation(1, TimeSpan.FromSeconds(0.25)));
    }

    static void Tell(string? choice) => Process.Start(Player, choice is null ? [] : [choice])!.Dispose();

    void OnChoose(object sender, RoutedEventArgs e) => Tell(((Button)sender).Name);

    void OnAsk(object sender, RoutedEventArgs e)
    {
        var ask = new Microsoft.Win32.OpenFileDialog
        {
            Title = "Play on the pump",
            Filter = "Videos and GIFs|*.mp4;*.mkv;*.webm;*.mov;*.avi;*.gif|All files|*.*",
            InitialDirectory = Path.Combine(AppContext.BaseDirectory, "Videos"),
        };
        if (ask.ShowDialog(this) == true) Tell(ask.FileName);
    }

    static string? Dropped(DragEventArgs e) => (e.Data.GetData(DataFormats.FileDrop) as string[])?[0];

    void OnDrag(object sender, DragEventArgs e)
    {
        e.Effects = Dropped(e) is null ? DragDropEffects.None : DragDropEffects.Copy;
        e.Handled = true;
        Ring(Dropped(e) is null ? 0 : 1);
    }

    void OnDragLeave(object sender, DragEventArgs e) => Ring(0);

    void OnDrop(object sender, DragEventArgs e)
    {
        Ring(0);
        if (Dropped(e) is { } dropped) Tell(dropped);
    }

    void Ring(double to) => DropRing.BeginAnimation(OpacityProperty, new DoubleAnimation(to, TimeSpan.FromSeconds(0.15)));

    void OnMinimize(object sender, RoutedEventArgs e) => WindowState = WindowState.Minimized;

    void OnClose(object sender, RoutedEventArgs e) => Close();

    [DllImport("dwmapi.dll")] static extern int DwmSetWindowAttribute(nint window, int what, ref int value, int size);
}
