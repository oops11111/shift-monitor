// Standalone Windows display probe. Build with the .NET Framework C# compiler.
// csc /nologo /optimize+ /r:System.Management.dll /out:ReadInput.exe scripts\ReadInput.cs
using System;
using System.IO;
using System.Management;
using System.Runtime.InteropServices;
using System.Text;
using System.Text.RegularExpressions;
using System.Threading;

internal static class ReadInput
{
    [StructLayout(LayoutKind.Sequential, Pack = 1, CharSet = CharSet.Unicode)]
    private struct Physical
    {
        public IntPtr Handle;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 128)] public string Description;
    }

    private delegate bool Callback(IntPtr monitor, IntPtr dc, IntPtr rect, IntPtr data);
    [DllImport("user32.dll", SetLastError = true)]
    private static extern bool EnumDisplayMonitors(IntPtr dc, IntPtr clip, Callback callback, IntPtr data);
    [DllImport("dxva2.dll", SetLastError = true)]
    private static extern bool GetNumberOfPhysicalMonitorsFromHMONITOR(IntPtr hmon, out uint count);
    [DllImport("dxva2.dll", SetLastError = true)]
    private static extern bool GetPhysicalMonitorsFromHMONITOR(IntPtr hmon, uint count, [Out] Physical[] group);
    [DllImport("dxva2.dll")]
    private static extern bool DestroyPhysicalMonitors(uint count, Physical[] group);
    [DllImport("dxva2.dll", SetLastError = true)]
    private static extern bool GetVCPFeatureAndVCPFeatureReply(IntPtr h, byte code, out uint kind, out uint value, out uint max);
    [DllImport("dxva2.dll", SetLastError = true)]
    private static extern bool GetCapabilitiesStringLength(IntPtr h, out uint length);
    [DllImport("dxva2.dll", SetLastError = true)]
    private static extern bool CapabilitiesRequestAndCapabilitiesReply(IntPtr h, [Out] byte[] data, uint length);

    private static readonly StringBuilder Report = new StringBuilder();
    private static int displays, replies;
    private static void Log(string format, params object[] args)
    {
        string line = String.Format(format, args);
        Report.AppendLine(line);
        Console.WriteLine(line);
    }

    // Windows describes the GPU connector. Keep it separate from the monitor's VCP value.
    private static void Connections()
    {
        using (var query = new ManagementObjectSearcher(@"root\wmi",
            "SELECT InstanceName, VideoOutputTechnology FROM WmiMonitorConnectionParams WHERE Active = TRUE"))
        using (var rows = query.Get())
        {
            foreach (ManagementObject row in rows)
            using (row)
            {
                string[] parts = Convert.ToString(row["InstanceName"]).Split('\\');
                uint port = Convert.ToUInt32(row["VideoOutputTechnology"]);
                Log("Windows: {0}   {1} ({2})", parts.Length > 1 ? parts[1] : "unknown",
                    port == 10 ? "DisplayPort" : port == 5 ? "HDMI" : "Other", port);
            }
        }
    }

    private static void Probe(Physical display)
    {
        Log("\nDisplay {0}: {1}", ++displays, display.Description);
        for (int i = 1; i <= 3; ++i)
        {
            uint kind, value, max;
            if (GetVCPFeatureAndVCPFeatureReply(display.Handle, 0x60, out kind, out value, out max))
            {
                ++replies;
                Log("  VCP 0x60 [{0}] = 0x{1:X2}   raw=0x{2:X4}", i, value & 255, value);
            }
            else Log("  VCP 0x60 [{0}] error 0x{1:X8}", i, Marshal.GetLastWin32Error());
            Thread.Sleep(400);
        }

        uint length;
        if (!GetCapabilitiesStringLength(display.Handle, out length) || length < 2 || length > 65536)
        {
            Log("  Capabilities unavailable");
            return;
        }
        byte[] data = new byte[length];
        if (!CapabilitiesRequestAndCapabilitiesReply(display.Handle, data, length))
        {
            Log("  Capabilities error 0x{0:X8}", Marshal.GetLastWin32Error());
            return;
        }
        string caps = Encoding.ASCII.GetString(data);
        Match model = Regex.Match(caps, @"(?i)(?:model\(|type\(lcd\))([\w .-]{1,64})[)]?(?=cmds\(|\))");
        Match inputs = Regex.Match(caps, @"(?i)\b60\s*\(([0-9a-f\s]+)\)");
        Log("  Model: {0}   Advertised inputs: {1}", model.Success ? model.Groups[1].Value : "unknown",
            inputs.Success ? inputs.Groups[1].Value.Trim() : "unknown");
    }

    private static bool Visit(IntPtr monitor, IntPtr dc, IntPtr rect, IntPtr data)
    {
        uint count;
        if (!GetNumberOfPhysicalMonitorsFromHMONITOR(monitor, out count))
        {
            Log("Enumeration error 0x{0:X8}", Marshal.GetLastWin32Error());
            return true;
        }
        if (count == 0) return true;
        var group = new Physical[count];
        if (!GetPhysicalMonitorsFromHMONITOR(monitor, count, group))
        {
            Log("Monitor handle error 0x{0:X8}", Marshal.GetLastWin32Error());
            return true;
        }
        try { foreach (Physical item in group) Probe(item); }
        finally { DestroyPhysicalMonitors(count, group); }
        return true;
    }

    private static int Main(string[] args)
    {
        Log("Shift Monitor - read-only input check");
        try { Connections(); }
        catch (Exception e) { Log("Windows connector unavailable ({0})", e.GetType().Name); }
        try
        {
            if (!EnumDisplayMonitors(IntPtr.Zero, IntPtr.Zero, Visit, IntPtr.Zero))
                Log("Enumeration error 0x{0:X8}", Marshal.GetLastWin32Error());
        }
        catch (Exception e) { Log("DDC unavailable ({0})", e.GetType().Name); }
        Log("\nDisplays: {0}   Valid replies: {1}", displays, replies);
        try
        {
            string name = "input-" + DateTime.Now.ToString("yyyyMMdd-HHmmss-fff") + ".txt";
            File.WriteAllText(Path.Combine(AppDomain.CurrentDomain.BaseDirectory, name), Report.ToString(), Encoding.UTF8);
            Console.WriteLine("Report next to this program: " + name);
        }
        catch (Exception) { Console.WriteLine("Cannot save report. Take a photo of this window."); }
        if (args.Length == 0 && !Console.IsInputRedirected)
        {
            Console.WriteLine("Press Enter to close.");
            Console.ReadLine();
        }
        return replies > 0 ? 0 : 1;
    }
}
