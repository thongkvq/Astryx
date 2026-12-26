using System;
using System.Collections;
using System.Collections.Generic;
using System.Diagnostics;
using System.Globalization;
using System.IO;
using System.Reflection;
using System.Security.Principal;
using System.Text;
using System.Threading;
using LibreHardwareMonitor.Hardware;

internal sealed class SensorValue
{
    public readonly double Value;
    public readonly string Unit;

    public SensorValue(double value, string unit)
    {
        Value = value;
        Unit = unit;
    }
}

internal sealed class SuperioChannel
{
    public int Idx;
    public string Name;
    public double Rpm;
    public double Pct;
}

internal sealed class SuperioSnapshot
{
    public string Mb;
    public readonly List<SuperioChannel> Channels = new List<SuperioChannel>();
}

internal sealed class OpenInfo
{
    public int Cpus;
    public int Mems;
    public bool HasSuperio;
}

internal sealed class DriveRecord
{
    public string Id;
    public string Name;
    public int Idx;
    public string Kind;
    public double? Temp;
    public double? Health;
    public double? Spare;
    public double? UsedPct;
    public double? WrittenGb;
    public double? ReadGb;
    public double? RBps;
    public double? WBps;
    public double? Activity;
}

internal sealed class CpuResult
{
    public readonly Dictionary<string, SensorValue> Values =
        new Dictionary<string, SensorValue>(StringComparer.Ordinal);
}

internal sealed class RamResult
{
    public readonly Dictionary<string, SensorValue> Values =
        new Dictionary<string, SensorValue>(StringComparer.Ordinal);
    public bool Touched;
}

internal sealed class StorageResult
{
    public readonly List<DriveRecord> Drives = new List<DriveRecord>();
}

internal sealed class SetSnapshot
{
    public bool RamActive;
    public bool RamEnabled;
    public double StorageInterval;
    public double CpuInterval;
    public double RamInterval;
    public bool StorageOn;
}

internal sealed class FanOpenInfo
{
    public string Name;
    public int Count;
}

internal sealed class FanChannelInfo
{
    public string Id;
    public int Idx;
    public string HwName;
    public double Rpm;
    public double Pwm;
    public string CtrlMode;
    public bool HasCtrl;
}

internal sealed class EneDevice
{
    public int BusPort;
    public int Addr;
    public string Name;
    public int Leds;
    public object Bus;
}

internal sealed class EneWriteItem
{
    public int Reg;
    public int Value;
}

internal static class EneProtocol
{
    public const int RegIndex = 0x00;
    public const int RegDataRw = 0x01;
    public const int RegDataRd = 0x81;
    public const int RegName = 0x1000;
    public const int NameLen = 16;
    public const int RegLedCount = 0x1C02;
    public const int RegDirect = 0x8020;
    public const int RegMode = 0x8021;
    public const int RegSpeed = 0x8022;
    public const int RegDirection = 0x8023;
    public const int RegApply = 0x80A0;
    public const int RegEffectColors = 0x8160;
    public const int RegDirectColors = 0x8100;

    public static int SwapReg(int reg)
    {
        int r = reg & 0xFFFF;
        return ((r << 8) & 0xFF00) | ((r >> 8) & 0xFF);
    }
}

// Cac kiem tra an toan thuan (khong dung phan cung).
internal static class WriteSafety
{
    public const int ProbeMin = 0x70;
    public const int ProbeMax = 0x77;
    public const int EneWriteAddr1 = 0x71;
    public const int EneWriteAddr2 = 0x73;
    public const int EneApplyReg = 0x80A0;
    public const int EneApplyFlashValue = 0xAA;
    public const int EneMaxReg = 0xFFFF;
    public const int EneMaxValue = 0xFF;

    public static bool IsEneProbeAddr(int addr)
    {
        return addr >= ProbeMin && addr <= ProbeMax;
    }

    public static bool IsEneWriteAddr(int addr)
    {
        return addr == EneWriteAddr1 || addr == EneWriteAddr2;
    }

    public static bool IsValidEneReg(int reg)
    {
        return reg >= 0 && reg <= EneMaxReg;
    }

    public static bool IsValidEneValue(int value)
    {
        return value >= 0 && value <= EneMaxValue;
    }

    public static bool IsForbiddenEneWrite(int reg, int value)
    {
        return reg == EneApplyReg && value == EneApplyFlashValue;
    }

    public static bool IsAllowedEneName(string name)
    {
        if (name == null)
        {
            return false;
        }
        return name.StartsWith("AUDA", StringComparison.Ordinal) ||
               name.StartsWith("AUMA", StringComparison.Ordinal);
    }

    public static int ClampLedCount(int leds)
    {
        if (leds < 1)
        {
            return 1;
        }
        if (leds > 16)
        {
            return 16;
        }
        return leds;
    }

    public static bool IsFiniteNumber(double value)
    {
        return !double.IsNaN(value) && !double.IsInfinity(value);
    }

    public static bool TryClampPwm(double pct, out double clamped)
    {
        clamped = 0.0;
        if (!IsFiniteNumber(pct))
        {
            return false;
        }
        if (pct < 0.0)
        {
            pct = 0.0;
        }
        else if (pct > 100.0)
        {
            pct = 100.0;
        }
        clamped = pct;
        return true;
    }
}

// Quyen ghi lay tu tham so dong lenh; mac dinh tu choi tat ca.
internal sealed class WritePermissions
{
    public bool Fan;
    public bool RamLed;

    public static WritePermissions Parse(string[] args)
    {
        WritePermissions perms = new WritePermissions();
        if (args == null)
        {
            return perms;
        }
        for (int i = 0; i < args.Length; i++)
        {
            string a = args[i];
            if (a == null)
            {
                continue;
            }
            if (a == "--allow-write")
            {
                if (i + 1 < args.Length)
                {
                    string next = args[i + 1];
                    if (next != null && !next.StartsWith("--", StringComparison.Ordinal))
                    {
                        perms.Allow(next);
                        i++;
                        continue;
                    }
                }
                perms.Fan = true;
                perms.RamLed = true;
            }
            else if (a.StartsWith("--allow-write=", StringComparison.Ordinal))
            {
                perms.Allow(a.Substring("--allow-write=".Length));
            }
        }
        return perms;
    }

    private void Allow(string value)
    {
        if (value == "fan")
        {
            Fan = true;
        }
        else if (value == "ram-led")
        {
            RamLed = true;
        }
    }
}

internal interface ILhmEngine : IDisposable
{
    OpenInfo Open(bool ramEnabled);
    CpuResult ReadCpu();
    RamResult ReadRam(bool smbus);
    StorageResult ReadStorage();
    SuperioSnapshot ReadSuperio();
    SuperioSnapshot Reprobe();
    FanOpenInfo FanOpen(bool reprobe);
    bool FanIsOpen();
    List<FanChannelInfo> FanSnapshot();
    bool FanSetPwm(int idx, double pct);
    bool FanSetBios(int idx);
    int FanRestore(bool onlyTouched);
    List<EneDevice> EneDetect();
    List<int> EneRead(int busPort, int addr, List<int> regs);
    int EneWrite(int busPort, int addr, List<EneWriteItem> writes);
    void Close();
}

internal static class Mono
{
    private static readonly Stopwatch Watch = Stopwatch.StartNew();

    public static double Now()
    {
        return (double)Watch.ElapsedTicks / (double)Stopwatch.Frequency;
    }
}

internal static class JsonOut
{
    public static void WriteString(StringBuilder sb, string s)
    {
        if (s == null)
        {
            sb.Append("null");
            return;
        }
        sb.Append('"');
        for (int i = 0; i < s.Length; i++)
        {
            char c = s[i];
            switch (c)
            {
                case '"':
                    sb.Append("\\\"");
                    break;
                case '\\':
                    sb.Append("\\\\");
                    break;
                case '\b':
                    sb.Append("\\b");
                    break;
                case '\f':
                    sb.Append("\\f");
                    break;
                case '\n':
                    sb.Append("\\n");
                    break;
                case '\r':
                    sb.Append("\\r");
                    break;
                case '\t':
                    sb.Append("\\t");
                    break;
                default:
                    if (c < ' ')
                    {
                        sb.Append("\\u");
                        sb.Append(((int)c).ToString("x4", CultureInfo.InvariantCulture));
                    }
                    else
                    {
                        sb.Append(c);
                    }
                    break;
            }
        }
        sb.Append('"');
    }

    public static void WriteNumber(StringBuilder sb, double v)
    {
        if (double.IsNaN(v) || double.IsInfinity(v))
        {
            sb.Append("null");
            return;
        }
        sb.Append(v.ToString("R", CultureInfo.InvariantCulture));
    }

    public static void WriteNumberOrNull(StringBuilder sb, double? v)
    {
        if (!v.HasValue)
        {
            sb.Append("null");
            return;
        }
        WriteNumber(sb, v.Value);
    }
}

internal sealed class JsonNumber
{
    public readonly double Value;
    public readonly string Raw;

    public JsonNumber(double value, string raw)
    {
        Value = value;
        Raw = raw;
    }
}

internal static class JsonParser
{
    public static object ParseText(string text)
    {
        Parser p = new Parser(text);
        object value = p.ParseValue();
        p.SkipWs();
        if (!p.AtEnd)
        {
            throw new FormatException("trailing");
        }
        return value;
    }

    private sealed class Parser
    {
        private readonly string s;
        private int i;

        public Parser(string text)
        {
            s = text;
            i = 0;
        }

        public bool AtEnd
        {
            get { return i >= s.Length; }
        }

        public void SkipWs()
        {
            while (i < s.Length)
            {
                char c = s[i];
                if (c == ' ' || c == '\t' || c == '\n' || c == '\r')
                {
                    i++;
                }
                else
                {
                    break;
                }
            }
        }

        public object ParseValue()
        {
            SkipWs();
            if (i >= s.Length)
            {
                throw new FormatException("eof");
            }
            char c = s[i];
            if (c == '{')
            {
                return ParseObject();
            }
            if (c == '[')
            {
                return ParseArray();
            }
            if (c == '"')
            {
                return ParseString();
            }
            if (c == 't')
            {
                Expect("true");
                return true;
            }
            if (c == 'f')
            {
                Expect("false");
                return false;
            }
            if (c == 'n')
            {
                Expect("null");
                return null;
            }
            if (c == '-' || (c >= '0' && c <= '9'))
            {
                return ParseNumber();
            }
            throw new FormatException("value");
        }

        private void Expect(string lit)
        {
            if (i + lit.Length > s.Length)
            {
                throw new FormatException("literal");
            }
            for (int k = 0; k < lit.Length; k++)
            {
                if (s[i + k] != lit[k])
                {
                    throw new FormatException("literal");
                }
            }
            i += lit.Length;
        }

        private Dictionary<string, object> ParseObject()
        {
            i++;
            Dictionary<string, object> d = new Dictionary<string, object>(StringComparer.Ordinal);
            SkipWs();
            if (i < s.Length && s[i] == '}')
            {
                i++;
                return d;
            }
            while (true)
            {
                SkipWs();
                if (i >= s.Length || s[i] != '"')
                {
                    throw new FormatException("key");
                }
                string key = ParseString();
                SkipWs();
                if (i >= s.Length || s[i] != ':')
                {
                    throw new FormatException("colon");
                }
                i++;
                object val = ParseValue();
                d[key] = val;
                SkipWs();
                if (i >= s.Length)
                {
                    throw new FormatException("eof");
                }
                char c = s[i];
                i++;
                if (c == '}')
                {
                    break;
                }
                if (c != ',')
                {
                    throw new FormatException("comma");
                }
            }
            return d;
        }

        private List<object> ParseArray()
        {
            i++;
            List<object> list = new List<object>();
            SkipWs();
            if (i < s.Length && s[i] == ']')
            {
                i++;
                return list;
            }
            while (true)
            {
                object val = ParseValue();
                list.Add(val);
                SkipWs();
                if (i >= s.Length)
                {
                    throw new FormatException("eof");
                }
                char c = s[i];
                i++;
                if (c == ']')
                {
                    break;
                }
                if (c != ',')
                {
                    throw new FormatException("comma");
                }
            }
            return list;
        }

        private string ParseString()
        {
            if (i >= s.Length || s[i] != '"')
            {
                throw new FormatException("string");
            }
            i++;
            StringBuilder sb = new StringBuilder();
            while (true)
            {
                if (i >= s.Length)
                {
                    throw new FormatException("string");
                }
                char c = s[i];
                i++;
                if (c == '"')
                {
                    break;
                }
                if (c == '\\')
                {
                    if (i >= s.Length)
                    {
                        throw new FormatException("escape");
                    }
                    char e = s[i];
                    i++;
                    switch (e)
                    {
                        case '"':
                            sb.Append('"');
                            break;
                        case '\\':
                            sb.Append('\\');
                            break;
                        case '/':
                            sb.Append('/');
                            break;
                        case 'b':
                            sb.Append('\b');
                            break;
                        case 'f':
                            sb.Append('\f');
                            break;
                        case 'n':
                            sb.Append('\n');
                            break;
                        case 'r':
                            sb.Append('\r');
                            break;
                        case 't':
                            sb.Append('\t');
                            break;
                        case 'u':
                            if (i + 4 > s.Length)
                            {
                                throw new FormatException("unicode");
                            }
                            int code = 0;
                            for (int k = 0; k < 4; k++)
                            {
                                int h = Hex(s[i + k]);
                                if (h < 0)
                                {
                                    throw new FormatException("unicode");
                                }
                                code = code * 16 + h;
                            }
                            i += 4;
                            sb.Append((char)code);
                            break;
                        default:
                            throw new FormatException("escape");
                    }
                }
                else
                {
                    if (c < ' ')
                    {
                        throw new FormatException("control");
                    }
                    sb.Append(c);
                }
            }
            return sb.ToString();
        }

        private static int Hex(char c)
        {
            if (c >= '0' && c <= '9')
            {
                return c - '0';
            }
            if (c >= 'a' && c <= 'f')
            {
                return c - 'a' + 10;
            }
            if (c >= 'A' && c <= 'F')
            {
                return c - 'A' + 10;
            }
            return -1;
        }

        private JsonNumber ParseNumber()
        {
            int start = i;
            if (s[i] == '-')
            {
                i++;
            }
            if (i >= s.Length)
            {
                throw new FormatException("number");
            }
            if (s[i] == '0')
            {
                i++;
            }
            else if (s[i] >= '1' && s[i] <= '9')
            {
                i++;
                while (i < s.Length && s[i] >= '0' && s[i] <= '9')
                {
                    i++;
                }
            }
            else
            {
                throw new FormatException("number");
            }
            if (i < s.Length && s[i] == '.')
            {
                i++;
                if (i >= s.Length || s[i] < '0' || s[i] > '9')
                {
                    throw new FormatException("number");
                }
                while (i < s.Length && s[i] >= '0' && s[i] <= '9')
                {
                    i++;
                }
            }
            if (i < s.Length && (s[i] == 'e' || s[i] == 'E'))
            {
                i++;
                if (i < s.Length && (s[i] == '+' || s[i] == '-'))
                {
                    i++;
                }
                if (i >= s.Length || s[i] < '0' || s[i] > '9')
                {
                    throw new FormatException("number");
                }
                while (i < s.Length && s[i] >= '0' && s[i] <= '9')
                {
                    i++;
                }
            }
            string raw = s.Substring(start, i - start);
            double v;
            if (!double.TryParse(raw, NumberStyles.Float, CultureInfo.InvariantCulture, out v))
            {
                throw new FormatException("number");
            }
            if (double.IsNaN(v) || double.IsInfinity(v))
            {
                throw new FormatException("number");
            }
            return new JsonNumber(v, raw);
        }
    }
}

internal sealed class LineOut
{
    private readonly TextWriter writer;
    private readonly object gate = new object();

    public LineOut(TextWriter w)
    {
        writer = w;
    }

    public void WriteLine(string line)
    {
        lock (gate)
        {
            try
            {
                writer.WriteLine(line);
                writer.Flush();
            }
            catch (IOException)
            {
            }
            catch (ObjectDisposedException)
            {
            }
        }
    }
}

internal sealed class ChannelBuild
{
    public int Idx;
    public double Rpm;
    public double Pct;
    public string FanName;
    public string ControlName;
}

internal sealed class LhmEngine : ILhmEngine
{
    private readonly object sync = new object();
    private readonly string lhmDir;
    private object computerObj;
    private object mbObj;
    private object sioObj;
    private bool opened;

    private bool fanOpen = false;
    private readonly Dictionary<int, ISensor> fanFans = new Dictionary<int, ISensor>();
    private readonly Dictionary<int, ISensor> fanCtrls = new Dictionary<int, ISensor>();
    private readonly HashSet<int> fanTouched = new HashSet<int>();

    private Assembly eneAssembly = null;
    private readonly List<EneDevice> eneDevices = new List<EneDevice>();

    public LhmEngine()
        : this(null)
    {
    }

    public LhmEngine(string lhmDir)
    {
        this.lhmDir = lhmDir;
    }

    public OpenInfo Open(bool ramEnabled)
    {
        lock (sync)
        {
            Computer c = new Computer();
            c.IsCpuEnabled = true;
            c.IsMemoryEnabled = ramEnabled;
            c.IsMotherboardEnabled = true;
            try
            {
                c.Open();
            }
            catch
            {
                try
                {
                    c.Close();
                }
                catch
                {
                }
                throw;
            }
            computerObj = c;
            opened = true;
            ScanSuperioLocked();
            int cpus = 0;
            int mems = 0;
            foreach (IHardware h in c.Hardware)
            {
                if (h.HardwareType == HardwareType.Cpu)
                {
                    cpus++;
                }
                else if (h.HardwareType == HardwareType.Memory)
                {
                    mems++;
                }
            }
            OpenInfo info = new OpenInfo();
            info.Cpus = cpus;
            info.Mems = mems;
            info.HasSuperio = sioObj != null;
            return info;
        }
    }

    private void ScanSuperioLocked()
    {
        mbObj = null;
        sioObj = null;
        Computer c = (Computer)computerObj;
        if (c == null)
        {
            return;
        }
        foreach (IHardware h in c.Hardware)
        {
            if (h.HardwareType != HardwareType.Motherboard)
            {
                continue;
            }
            mbObj = h;
            foreach (IHardware sub in h.SubHardware)
            {
                sub.Update();
                bool has = false;
                foreach (ISensor s in sub.Sensors)
                {
                    if (s.SensorType == SensorType.Fan || s.SensorType == SensorType.Control)
                    {
                        has = true;
                        break;
                    }
                }
                if (has)
                {
                    sioObj = sub;
                    break;
                }
            }
            if (sioObj != null)
            {
                break;
            }
        }
    }

    public CpuResult ReadCpu()
    {
        lock (sync)
        {
            CpuResult result = new CpuResult();
            Dictionary<string, SensorValue> outMap = result.Values;
            List<double> cores = new List<double>();
            double? avg = null;
            if (opened && computerObj != null)
            {
                Computer c = (Computer)computerObj;
                foreach (IHardware h in c.Hardware)
                {
                    if (h.HardwareType != HardwareType.Cpu)
                    {
                        continue;
                    }
                    List<object> all = new List<object>();
                    CollectAll(h, all);
                    foreach (object hwObj in all)
                    {
                        IHardware hw = (IHardware)hwObj;
                        hw.Update();
                        if (hw.Sensors == null)
                        {
                            continue;
                        }
                        foreach (ISensor s in hw.Sensors)
                        {
                            if (!s.Value.HasValue)
                            {
                                continue;
                            }
                            double v = (double)s.Value.Value;
                            if (s.SensorType == SensorType.Clock)
                            {
                                string n = s.Name;
                                if (n == null)
                                {
                                    n = "";
                                }
                                if (n.IndexOf("Average", StringComparison.Ordinal) >= 0 &&
                                    n.IndexOf("Effective", StringComparison.Ordinal) < 0)
                                {
                                    avg = v;
                                }
                                else if (n.StartsWith("Core #", StringComparison.Ordinal) && v > 100.0)
                                {
                                    cores.Add(v);
                                }
                                continue;
                            }
                            if (s.SensorType == SensorType.Temperature)
                            {
                                outMap["CPU / " + s.Name] = new SensorValue(v, "\u00B0C");
                            }
                            else if (s.SensorType == SensorType.Power && s.Name == "Package")
                            {
                                outMap["CPU / Package Power"] = new SensorValue(v, "W");
                            }
                            else if (s.SensorType == SensorType.Load && s.Name == "CPU Total")
                            {
                                outMap["CPU / Load"] = new SensorValue(v, "%");
                            }
                        }
                    }
                }
            }
            if (cores.Count > 0 || (avg.HasValue && avg.Value != 0.0))
            {
                double clock;
                if (avg.HasValue && avg.Value != 0.0)
                {
                    clock = avg.Value;
                }
                else
                {
                    double sum = 0.0;
                    for (int i = 0; i < cores.Count; i++)
                    {
                        sum += cores[i];
                    }
                    clock = sum / (double)cores.Count;
                }
                outMap["CPU / Clock"] = new SensorValue(clock, "MHz");
            }
            if (cores.Count > 0)
            {
                double max = cores[0];
                for (int i = 1; i < cores.Count; i++)
                {
                    if (cores[i] > max)
                    {
                        max = cores[i];
                    }
                }
                outMap["CPU / Clock Max"] = new SensorValue(max, "MHz");
            }
            return result;
        }
    }

    public RamResult ReadRam(bool smbus)
    {
        lock (sync)
        {
            RamResult result = new RamResult();
            bool touched = false;
            if (opened && computerObj != null)
            {
                Computer c = (Computer)computerObj;
                foreach (IHardware h in c.Hardware)
                {
                    if (h.HardwareType != HardwareType.Memory)
                    {
                        continue;
                    }
                    List<object> all = new List<object>();
                    CollectAll(h, all);
                    foreach (object hwObj in all)
                    {
                        IHardware hw = (IHardware)hwObj;
                        bool dimm = IsDimm(hwObj);
                        if (dimm && !smbus)
                        {
                            continue;
                        }
                        hw.Update();
                        if (dimm)
                        {
                            touched = true;
                        }
                        if (hw.Sensors == null)
                        {
                            continue;
                        }
                        foreach (ISensor s in hw.Sensors)
                        {
                            if (!s.Value.HasValue)
                            {
                                continue;
                            }
                            double v = (double)s.Value.Value;
                            if (s.SensorType == SensorType.Temperature && s.Index == 0)
                            {
                                result.Values["RAM / " + hw.Name] = new SensorValue(v, "\u00B0C");
                            }
                            else if (s.SensorType == SensorType.Load &&
                                     Contains(s.Name, "Memory") &&
                                     StartsWith(hw.Name, "Total"))
                            {
                                result.Values["RAM / Load"] = new SensorValue(v, "%");
                            }
                        }
                    }
                }
            }
            result.Touched = touched;
            return result;
        }
    }

    public StorageResult ReadStorage()
    {
        lock (sync)
        {
            StorageResult result = new StorageResult();
            if (!opened || computerObj == null)
            {
                return result;
            }
            Computer c = (Computer)computerObj;
            if (!c.IsStorageEnabled)
            {
                c.IsStorageEnabled = true;
            }
            int idx = 0;
            foreach (IHardware hw in c.Hardware)
            {
                if (hw.HardwareType != HardwareType.Storage)
                {
                    continue;
                }
                hw.Update();
                DriveRecord d = new DriveRecord();
                string ident = hw.Identifier == null ? "" : hw.Identifier.ToString();
                d.Id = ident;
                d.Name = hw.Name == null ? "" : hw.Name;
                d.Idx = idx;
                if (ident.ToLowerInvariant().IndexOf("nvme", StringComparison.Ordinal) >= 0)
                {
                    d.Kind = "NVMe";
                }
                else
                {
                    d.Kind = "SATA";
                }
                if (hw.Sensors != null)
                {
                    foreach (ISensor sn in hw.Sensors)
                    {
                        if (!sn.Value.HasValue)
                        {
                            continue;
                        }
                        double v = (double)sn.Value.Value;
                        string n = sn.Name == null ? "" : sn.Name;
                        SensorType t = sn.SensorType;
                        if (t == SensorType.Temperature)
                        {
                            if (!d.Temp.HasValue || n == "Temperature" || n == "Composite Temperature")
                            {
                                d.Temp = v;
                            }
                        }
                        else if (t == SensorType.Level)
                        {
                            if (n == "Percentage Used")
                            {
                                double hlt = 100.0 - v;
                                if (double.IsNaN(hlt) || hlt < 0.0)
                                {
                                    hlt = 0.0;
                                }
                                d.Health = hlt;
                            }
                            else if (n == "Remaining Life")
                            {
                                d.Health = v;
                            }
                            else if (n == "Available Spare")
                            {
                                d.Spare = v;
                            }
                        }
                        else if (t == SensorType.Load)
                        {
                            if (n == "Used Space")
                            {
                                d.UsedPct = v;
                            }
                            else if (n == "Total Activity")
                            {
                                d.Activity = v;
                            }
                        }
                        else if (t == SensorType.Data)
                        {
                            if (n == "Data Written" || n == "Total Bytes Written" || n == "Host Writes")
                            {
                                d.WrittenGb = v;
                            }
                            else if (n == "Data Read" || n == "Total Bytes Read" || n == "Host Reads")
                            {
                                d.ReadGb = v;
                            }
                        }
                        else if (t == SensorType.Throughput)
                        {
                            if (n == "Read Rate")
                            {
                                d.RBps = v;
                            }
                            else if (n == "Write Rate")
                            {
                                d.WBps = v;
                            }
                        }
                    }
                }
                result.Drives.Add(d);
                idx++;
            }
            return result;
        }
    }

    public SuperioSnapshot ReadSuperio()
    {
        lock (sync)
        {
            if (opened && sioObj != null)
            {
                try
                {
                    ((IHardware)sioObj).Update();
                }
                catch
                {
                }
            }
            return BuildSuperioLocked();
        }
    }

    public SuperioSnapshot Reprobe()
    {
        lock (sync)
        {
            if (!opened || computerObj == null)
            {
                return BuildSuperioLocked();
            }
            RescanSuperioLocked();
            if (sioObj != null)
            {
                try
                {
                    ((IHardware)sioObj).Update();
                }
                catch
                {
                }
            }
            return BuildSuperioLocked();
        }
    }

    private void RescanSuperioLocked()
    {
        ScanSuperioLocked();
        if (sioObj == null)
        {
            try
            {
                Computer c = (Computer)computerObj;
                c.IsMotherboardEnabled = false;
                c.IsMotherboardEnabled = true;
                ScanSuperioLocked();
            }
            catch (Exception)
            {
            }
        }
    }

    public FanOpenInfo FanOpen(bool reprobe)
    {
        lock (sync)
        {
            if (!opened || computerObj == null)
            {
                throw new InvalidOperationException("Chưa mở được thư viện LHM.");
            }
            if (reprobe || sioObj == null)
            {
                RescanSuperioLocked();
            }
            if (sioObj == null)
            {
                throw new InvalidOperationException("Không tìm thấy bộ điều khiển quạt trên mainboard.");
            }
            IHardware sio = (IHardware)sioObj;
            sio.Update();
            Dictionary<int, ISensor> fans = new Dictionary<int, ISensor>();
            Dictionary<int, ISensor> ctrls = new Dictionary<int, ISensor>();
            if (sio.Sensors != null)
            {
                foreach (ISensor s in sio.Sensors)
                {
                    if (s.SensorType == SensorType.Fan)
                    {
                        fans[s.Index] = s;
                    }
                    else if (s.SensorType == SensorType.Control && s.Control != null)
                    {
                        ctrls[s.Index] = s;
                    }
                }
            }
            fanFans.Clear();
            foreach (KeyValuePair<int, ISensor> kv in fans)
            {
                fanFans[kv.Key] = kv.Value;
            }
            fanCtrls.Clear();
            foreach (KeyValuePair<int, ISensor> kv in ctrls)
            {
                fanCtrls[kv.Key] = kv.Value;
            }
            fanOpen = true;
            FanOpenInfo info = new FanOpenInfo();
            string nm = sio.Name;
            info.Name = (nm == null || nm.Length == 0) ? "SuperIO" : nm;
            info.Count = fanFans.Count > fanCtrls.Count ? fanFans.Count : fanCtrls.Count;
            return info;
        }
    }

    public bool FanIsOpen()
    {
        lock (sync)
        {
            return fanOpen && sioObj != null;
        }
    }

    public List<FanChannelInfo> FanSnapshot()
    {
        lock (sync)
        {
            List<FanChannelInfo> result = new List<FanChannelInfo>();
            if (!fanOpen)
            {
                return result;
            }
            if (sioObj == null)
            {
                return result;
            }
            try
            {
                ((IHardware)sioObj).Update();
            }
            catch (Exception)
            {
            }
            SortedSet<int> idxs = new SortedSet<int>();
            foreach (int k in fanFans.Keys)
            {
                idxs.Add(k);
            }
            foreach (int k in fanCtrls.Keys)
            {
                idxs.Add(k);
            }
            foreach (int idx in idxs)
            {
                ISensor fs;
                ISensor cs;
                fanFans.TryGetValue(idx, out fs);
                fanCtrls.TryGetValue(idx, out cs);
                FanChannelInfo info = new FanChannelInfo();
                info.Idx = idx;
                info.Id = idx.ToString(CultureInfo.InvariantCulture);
                info.Rpm = (fs != null && fs.Value.HasValue) ? (double)fs.Value.Value : 0.0;
                info.Pwm = (cs != null && cs.Value.HasValue) ? (double)cs.Value.Value : 0.0;
                info.CtrlMode = (cs != null && cs.Control != null) ? cs.Control.ControlMode.ToString() : "";
                string nm = null;
                if (cs != null)
                {
                    nm = cs.Name;
                }
                else if (fs != null)
                {
                    nm = fs.Name;
                }
                if (nm == null)
                {
                    nm = "Fan #" + (idx + 1).ToString(CultureInfo.InvariantCulture);
                }
                info.HwName = nm;
                info.HasCtrl = cs != null && cs.Control != null;
                result.Add(info);
            }
            return result;
        }
    }

    public bool FanSetPwm(int idx, double pct)
    {
        lock (sync)
        {
            if (!fanOpen || sioObj == null)
            {
                return false;
            }
            double clamped;
            if (!WriteSafety.TryClampPwm(pct, out clamped))
            {
                return false;
            }
            ISensor cs;
            if (!fanCtrls.TryGetValue(idx, out cs) || cs == null || cs.Control == null)
            {
                return false;
            }
            // Danh dau truoc: ghi loi giua chung van duoc tra ve BIOS khi thoat.
            fanTouched.Add(idx);
            cs.Control.SetSoftware((float)clamped);
            return true;
        }
    }

    public bool FanSetBios(int idx)
    {
        lock (sync)
        {
            if (!fanOpen || sioObj == null)
            {
                return false;
            }
            ISensor cs;
            if (!fanCtrls.TryGetValue(idx, out cs) || cs == null || cs.Control == null)
            {
                return false;
            }
            cs.Control.SetDefault();
            fanTouched.Remove(idx);
            return true;
        }
    }

    public int FanRestore(bool onlyTouched)
    {
        lock (sync)
        {
            if (!fanOpen || sioObj == null)
            {
                return 0;
            }
            return FanRestoreLocked(onlyTouched);
        }
    }

    private int FanRestoreLocked(bool onlyTouched)
    {
        List<int> targets = new List<int>();
        if (onlyTouched)
        {
            foreach (int k in fanTouched)
            {
                targets.Add(k);
            }
        }
        else
        {
            foreach (int k in fanCtrls.Keys)
            {
                targets.Add(k);
            }
        }
        targets.Sort();
        int ok = 0;
        for (int i = 0; i < targets.Count; i++)
        {
            ISensor cs;
            if (!fanCtrls.TryGetValue(targets[i], out cs) || cs == null || cs.Control == null)
            {
                continue;
            }
            try
            {
                cs.Control.SetDefault();
                ok++;
                // Chi bo kenh da tra thanh cong; kenh loi giu lai de thu lai sau.
                fanTouched.Remove(targets[i]);
            }
            catch (Exception)
            {
            }
        }
        return ok;
    }

    // Chi trong detect moi duoc ghi so thanh ghi toi 0x70..0x77;
    // ene_read/ene_write chi duoc 0x71/0x73 va thiet bi da xac minh.
    public List<EneDevice> EneDetect()
    {
        lock (sync)
        {
            if (!opened || computerObj == null)
            {
                throw new InvalidOperationException("Chưa mở được thư viện LHM.");
            }
            Computer c = (Computer)computerObj;
            try
            {
                if (!c.IsMemoryEnabled)
                {
                    c.IsMemoryEnabled = true;
                    // KHONG goi c.Update(): Computer cua LHM khong co ham nay (loi CS1061).
                }
            }
            catch (Exception e)
            {
                throw new InvalidOperationException("Không bật được nhóm Memory của LHM: " + UnwrapMessage(e));
            }
            List<object> buses = EneGetBusesLocked();
            if (buses.Count == 0)
            {
                throw new InvalidOperationException("Không có SMBus nào của LHM. Cần bật nhóm Memory (Administrator + driver PawnIO) rồi thử lại.");
            }
            List<EneDevice> found = new List<EneDevice>();
            for (int bi = 0; bi < buses.Count; bi++)
            {
                object bus = buses[bi];
                int port = EneBusPort(bus, bi);
                for (int addr = WriteSafety.ProbeMin; addr <= WriteSafety.ProbeMax; addr++)
                {
                    object pres = null;
                    try
                    {
                        pres = EneInvoke(bus, "i2c_smbus_read_byte", new object[] { addr });
                    }
                    catch (Exception)
                    {
                        continue;
                    }
                    if (pres == null)
                    {
                        continue;
                    }
                    int prc;
                    if (!TryToInt(pres, out prc) || prc < 0)
                    {
                        continue;
                    }
                    byte[] raw = new byte[EneProtocol.NameLen];
                    bool nameOk = true;
                    for (int i = 0; i < EneProtocol.NameLen; i++)
                    {
                        int rv;
                        try
                        {
                            rv = EneReadRegRawLocked(bus, addr, EneProtocol.RegName + i);
                        }
                        catch (Exception)
                        {
                            nameOk = false;
                            break;
                        }
                        raw[i] = (byte)rv;
                    }
                    if (!nameOk)
                    {
                        continue;
                    }
                    string name = DecodeEneName(raw);
                    if (!WriteSafety.IsAllowedEneName(name))
                    {
                        continue;
                    }
                    int rawLeds;
                    try
                    {
                        rawLeds = EneReadRegRawLocked(bus, addr, EneProtocol.RegLedCount);
                    }
                    catch (Exception)
                    {
                        continue;
                    }
                    EneDevice dev = new EneDevice();
                    dev.Bus = bus;
                    dev.BusPort = port;
                    dev.Addr = addr;
                    dev.Name = name;
                    dev.Leds = WriteSafety.ClampLedCount(rawLeds);
                    found.Add(dev);
                }
            }
            eneDevices.Clear();
            for (int i = 0; i < found.Count; i++)
            {
                eneDevices.Add(found[i]);
            }
            List<EneDevice> result = new List<EneDevice>();
            for (int i = 0; i < found.Count; i++)
            {
                result.Add(found[i]);
            }
            return result;
        }
    }

    public List<int> EneRead(int busPort, int addr, List<int> regs)
    {
        lock (sync)
        {
            if (!opened)
            {
                throw new InvalidOperationException("Chưa mở được thư viện LHM.");
            }
            if (!WriteSafety.IsEneWriteAddr(addr))
            {
                throw new InvalidOperationException("Địa chỉ LED RAM không hợp lệ (chỉ cho phép 0x71 hoặc 0x73).");
            }
            EneDevice dev = EneFindVerifiedLocked(busPort, addr);
            if (dev == null)
            {
                throw new InvalidOperationException("Thiết bị LED RAM 0x" + addr.ToString("X2", CultureInfo.InvariantCulture) +
                    " trên bus " + busPort.ToString(CultureInfo.InvariantCulture) +
                    " chưa được xác minh. Chạy ene_detect trước.");
            }
            if (regs == null || regs.Count == 0)
            {
                throw new InvalidOperationException("Danh sách thanh ghi rỗng.");
            }
            if (regs.Count > 256)
            {
                throw new InvalidOperationException("Danh sách thanh ghi quá lớn (tối đa 256).");
            }
            List<int> values = new List<int>();
            for (int i = 0; i < regs.Count; i++)
            {
                int reg = regs[i];
                if (!WriteSafety.IsValidEneReg(reg))
                {
                    throw new InvalidOperationException("Thanh ghi không hợp lệ (0..65535): " + reg.ToString(CultureInfo.InvariantCulture));
                }
                values.Add(EneReadRegRawLocked(dev.Bus, dev.Addr, reg));
            }
            return values;
        }
    }

    public int EneWrite(int busPort, int addr, List<EneWriteItem> writes)
    {
        lock (sync)
        {
            if (!opened)
            {
                throw new InvalidOperationException("Chưa mở được thư viện LHM.");
            }
            if (!WriteSafety.IsEneWriteAddr(addr))
            {
                throw new InvalidOperationException("Địa chỉ LED RAM không hợp lệ (chỉ cho phép 0x71 hoặc 0x73).");
            }
            EneDevice dev = EneFindVerifiedLocked(busPort, addr);
            if (dev == null)
            {
                throw new InvalidOperationException("Thiết bị LED RAM 0x" + addr.ToString("X2", CultureInfo.InvariantCulture) +
                    " trên bus " + busPort.ToString(CultureInfo.InvariantCulture) +
                    " chưa được xác minh. Chạy ene_detect trước.");
            }
            if (writes == null || writes.Count == 0)
            {
                throw new InvalidOperationException("Danh sách writes rỗng.");
            }
            if (writes.Count > 1024)
            {
                throw new InvalidOperationException("Danh sách writes quá lớn (tối đa 1024).");
            }
            for (int i = 0; i < writes.Count; i++)
            {
                EneWriteItem it = writes[i];
                if (it == null)
                {
                    throw new InvalidOperationException("Phần tử ghi không hợp lệ tại vị trí " + i.ToString(CultureInfo.InvariantCulture) + ".");
                }
                if (!WriteSafety.IsValidEneReg(it.Reg))
                {
                    throw new InvalidOperationException("Thanh ghi không hợp lệ (0..65535): " + it.Reg.ToString(CultureInfo.InvariantCulture));
                }
                if (!WriteSafety.IsValidEneValue(it.Value))
                {
                    throw new InvalidOperationException("Giá trị ghi không hợp lệ (0..255): " + it.Value.ToString(CultureInfo.InvariantCulture));
                }
                if (WriteSafety.IsForbiddenEneWrite(it.Reg, it.Value))
                {
                    throw new InvalidOperationException("Từ chối ghi 0xAA vào 0x80A0 (lệnh ghi flash).");
                }
            }
            int done = 0;
            for (int i = 0; i < writes.Count; i++)
            {
                EneWriteItem it = writes[i];
                EneWriteRegLocked(dev, it.Reg, it.Value);
                done++;
            }
            return done;
        }
    }

    private EneDevice EneFindVerifiedLocked(int busPort, int addr)
    {
        for (int i = 0; i < eneDevices.Count; i++)
        {
            EneDevice d = eneDevices[i];
            if (d.BusPort == busPort && d.Addr == addr)
            {
                return d;
            }
        }
        return null;
    }

    private bool EneIsVerifiedLocked(EneDevice dev)
    {
        for (int i = 0; i < eneDevices.Count; i++)
        {
            EneDevice d = eneDevices[i];
            if (object.ReferenceEquals(d.Bus, dev.Bus) && d.Addr == dev.Addr)
            {
                return true;
            }
        }
        return false;
    }

    // Chi detect goi truc tiep voi 0x70..0x77; ene_read kiem tra 0x71/0x73
    // va thiet bi da xac minh truoc khi goi ham nay.
    private int EneReadRegRawLocked(object bus, int addr, int reg)
    {
        if (!WriteSafety.IsEneProbeAddr(addr))
        {
            throw new InvalidOperationException("Từ chối đọc địa chỉ ngoài 0x70-0x77: 0x" + addr.ToString("X2", CultureInfo.InvariantCulture));
        }
        if (!WriteSafety.IsValidEneReg(reg))
        {
            throw new InvalidOperationException("Thanh ghi không hợp lệ: " + reg.ToString(CultureInfo.InvariantCulture));
        }
        int word = EneProtocol.SwapReg(reg);
        object rcObj = EneInvoke(bus, "i2c_smbus_write_word_data", new object[] { addr, EneProtocol.RegIndex, word });
        if (rcObj != null)
        {
            int rc;
            if (!TryToInt(rcObj, out rc) || rc < 0)
            {
                throw new InvalidOperationException("Ghi số thanh ghi 0x" + reg.ToString("X4", CultureInfo.InvariantCulture) +
                    " tới 0x" + addr.ToString("X2", CultureInfo.InvariantCulture) + " lỗi (" + FmtReturn(rcObj) + ").");
            }
        }
        object vObj = EneInvoke(bus, "i2c_smbus_read_byte_data", new object[] { addr, EneProtocol.RegDataRd });
        if (vObj == null)
        {
            throw new InvalidOperationException("Đọc thanh ghi 0x" + reg.ToString("X4", CultureInfo.InvariantCulture) +
                " của 0x" + addr.ToString("X2", CultureInfo.InvariantCulture) + " lỗi (null).");
        }
        int v;
        if (!TryToInt(vObj, out v) || v < 0)
        {
            throw new InvalidOperationException("Đọc thanh ghi 0x" + reg.ToString("X4", CultureInfo.InvariantCulture) +
                " của 0x" + addr.ToString("X2", CultureInfo.InvariantCulture) + " lỗi (" + FmtReturn(vObj) + ").");
        }
        return v & 0xFF;
    }

    // Ham ghi cap thap duy nhat; chi nhan thiet bi da xac minh o 0x71/0x73.
    private void EneWriteRegLocked(EneDevice dev, int reg, int value)
    {
        if (dev == null)
        {
            throw new InvalidOperationException("Thiết bị LED RAM không hợp lệ.");
        }
        if (!WriteSafety.IsEneWriteAddr(dev.Addr))
        {
            throw new InvalidOperationException("Từ chối ghi địa chỉ ngoài 0x71/0x73: 0x" + dev.Addr.ToString("X2", CultureInfo.InvariantCulture));
        }
        if (!EneIsVerifiedLocked(dev))
        {
            throw new InvalidOperationException("Từ chối ghi 0x" + dev.Addr.ToString("X2", CultureInfo.InvariantCulture) +
                ": thiết bị chưa được xác minh (tên ENE).");
        }
        if (!WriteSafety.IsValidEneReg(reg))
        {
            throw new InvalidOperationException("Thanh ghi không hợp lệ: " + reg.ToString(CultureInfo.InvariantCulture));
        }
        if (!WriteSafety.IsValidEneValue(value))
        {
            throw new InvalidOperationException("Giá trị ghi không hợp lệ: " + value.ToString(CultureInfo.InvariantCulture));
        }
        if (WriteSafety.IsForbiddenEneWrite(reg, value))
        {
            throw new InvalidOperationException("Từ chối ghi 0xAA vào 0x80A0 (lệnh ghi flash).");
        }
        int word = EneProtocol.SwapReg(reg);
        object rcObj = EneInvoke(dev.Bus, "i2c_smbus_write_word_data", new object[] { dev.Addr, EneProtocol.RegIndex, word });
        if (rcObj != null)
        {
            int rc;
            if (!TryToInt(rcObj, out rc) || rc < 0)
            {
                throw new InvalidOperationException("Ghi số thanh ghi 0x" + reg.ToString("X4", CultureInfo.InvariantCulture) +
                    " tới 0x" + dev.Addr.ToString("X2", CultureInfo.InvariantCulture) + " lỗi (" + FmtReturn(rcObj) + ").");
            }
        }
        object rc2 = EneInvoke(dev.Bus, "i2c_smbus_write_byte_data", new object[] { dev.Addr, EneProtocol.RegDataRw, value });
        if (rc2 != null)
        {
            int rc;
            if (!TryToInt(rc2, out rc) || rc < 0)
            {
                throw new InvalidOperationException("Ghi thanh ghi 0x" + reg.ToString("X4", CultureInfo.InvariantCulture) +
                    " tới 0x" + dev.Addr.ToString("X2", CultureInfo.InvariantCulture) + " lỗi (" + FmtReturn(rc2) + ").");
            }
        }
    }

    private List<object> EneGetBusesLocked()
    {
        Assembly asm = eneAssembly;
        if (asm == null)
        {
            asm = EneFindLoadedAssembly();
        }
        if (asm == null)
        {
            string path = null;
            if (lhmDir != null && lhmDir.Length > 0)
            {
                path = Path.Combine(lhmDir, "RAMSPDToolkit-NDD.dll");
            }
            if (path == null || !File.Exists(path))
            {
                throw new InvalidOperationException("Chưa có thư viện RAMSPDToolkit-NDD.dll trong thư mục lhm.");
            }
            try
            {
                asm = Assembly.LoadFrom(path);
            }
            catch (Exception e)
            {
                throw new InvalidOperationException("Không nạp được thư viện RAMSPDToolkit-NDD.dll: " + UnwrapMessage(e));
            }
        }
        eneAssembly = asm;
        Type mgr = asm.GetType("RAMSPDToolkit.I2CSMBus.SMBusManager", false, false);
        if (mgr == null)
        {
            throw new InvalidOperationException("Không tìm thấy SMBusManager trong RAMSPDToolkit.");
        }
        PropertyInfo prop = mgr.GetProperty("RegisteredSMBuses", BindingFlags.Public | BindingFlags.Static | BindingFlags.FlattenHierarchy);
        FieldInfo field = null;
        if (prop == null)
        {
            field = mgr.GetField("RegisteredSMBuses", BindingFlags.Public | BindingFlags.Static | BindingFlags.FlattenHierarchy);
        }
        if (prop == null && field == null)
        {
            throw new InvalidOperationException("Không tìm thấy danh sách SMBus (RegisteredSMBuses) của RAMSPDToolkit.");
        }
        object busesObj = null;
        try
        {
            if (prop != null)
            {
                busesObj = prop.GetValue(null, null);
            }
            else
            {
                busesObj = field.GetValue(null);
            }
        }
        catch (Exception e)
        {
            throw new InvalidOperationException("Không lấy được danh sách SMBus của LHM: " + UnwrapMessage(e));
        }
        List<object> result = new List<object>();
        if (busesObj == null)
        {
            return result;
        }
        IEnumerable en = busesObj as IEnumerable;
        if (en == null)
        {
            return result;
        }
        foreach (object b in en)
        {
            if (b != null)
            {
                result.Add(b);
            }
        }
        return result;
    }

    private static Assembly EneFindLoadedAssembly()
    {
        Assembly[] loaded = AppDomain.CurrentDomain.GetAssemblies();
        for (int i = 0; i < loaded.Length; i++)
        {
            Assembly a = loaded[i];
            if (a == null)
            {
                continue;
            }
            string name = null;
            try
            {
                name = a.GetName().Name;
            }
            catch (Exception)
            {
            }
            if (name != null && name.StartsWith("RAMSPDToolkit", StringComparison.OrdinalIgnoreCase))
            {
                return a;
            }
        }
        return null;
    }

    private static int EneBusPort(object bus, int index)
    {
        try
        {
            if (bus == null)
            {
                return index;
            }
            Type t = bus.GetType();
            PropertyInfo isSet = t.GetProperty("IsPortIDSet", BindingFlags.Public | BindingFlags.Instance);
            if (isSet != null)
            {
                object setObj = isSet.GetValue(bus, null);
                if (!ReflectBool(setObj))
                {
                    return index;
                }
            }
            PropertyInfo pid = t.GetProperty("PortID", BindingFlags.Public | BindingFlags.Instance);
            if (pid != null)
            {
                object v = pid.GetValue(bus, null);
                if (v != null)
                {
                    return Convert.ToInt32(v, CultureInfo.InvariantCulture);
                }
            }
        }
        catch (Exception)
        {
        }
        return index;
    }

    private static bool ReflectBool(object v)
    {
        if (v == null)
        {
            return false;
        }
        if (v is bool)
        {
            return (bool)v;
        }
        return true;
    }

    private static object EneInvoke(object bus, string method, object[] args)
    {
        if (bus == null)
        {
            throw new InvalidOperationException("Không có SMBus để thực hiện lệnh.");
        }
        Type t = bus.GetType();
        MethodInfo[] methods = t.GetMethods(BindingFlags.Public | BindingFlags.Instance);
        MethodInfo chosen = null;
        MethodInfo fallback = null;
        for (int i = 0; i < methods.Length; i++)
        {
            MethodInfo m = methods[i];
            if (m.Name != method)
            {
                continue;
            }
            ParameterInfo[] ps = m.GetParameters();
            if (ps.Length != args.Length)
            {
                continue;
            }
            if (fallback == null)
            {
                fallback = m;
            }
            bool numeric = true;
            for (int k = 0; k < ps.Length; k++)
            {
                if (!IsNumericParam(ps[k].ParameterType))
                {
                    numeric = false;
                    break;
                }
            }
            if (numeric)
            {
                chosen = m;
                break;
            }
        }
        if (chosen == null)
        {
            chosen = fallback;
        }
        if (chosen == null)
        {
            throw new InvalidOperationException("Không tìm thấy hàm SMBus: " + method);
        }
        ParameterInfo[] pars = chosen.GetParameters();
        object[] conv = new object[pars.Length];
        for (int i = 0; i < pars.Length; i++)
        {
            object a = args[i];
            if (a == null)
            {
                conv[i] = null;
            }
            else if (pars[i].ParameterType.IsInstanceOfType(a))
            {
                conv[i] = a;
            }
            else
            {
                try
                {
                    conv[i] = Convert.ChangeType(a, pars[i].ParameterType, CultureInfo.InvariantCulture);
                }
                catch (Exception e)
                {
                    throw new InvalidOperationException("Tham số SMBus không hợp lệ (" + method + "): " + UnwrapMessage(e));
                }
            }
        }
        try
        {
            return chosen.Invoke(bus, conv);
        }
        catch (TargetInvocationException tie)
        {
            if (tie.InnerException != null)
            {
                throw new InvalidOperationException(UnwrapMessage(tie), tie);
            }
            throw;
        }
        catch (Exception e)
        {
            throw new InvalidOperationException("Lỗi gọi SMBus " + method + ": " + UnwrapMessage(e), e);
        }
    }

    private static bool IsNumericParam(Type pt)
    {
        if (pt == typeof(byte) || pt == typeof(sbyte) || pt == typeof(short) || pt == typeof(ushort) ||
            pt == typeof(int) || pt == typeof(uint) || pt == typeof(long) || pt == typeof(ulong))
        {
            return true;
        }
        return false;
    }

    private static bool TryToInt(object v, out int value)
    {
        value = 0;
        if (v == null)
        {
            return false;
        }
        try
        {
            value = Convert.ToInt32(v, CultureInfo.InvariantCulture);
            return true;
        }
        catch (Exception)
        {
            return false;
        }
    }

    private static string FmtReturn(object v)
    {
        if (v == null)
        {
            return "null";
        }
        try
        {
            return Convert.ToInt32(v, CultureInfo.InvariantCulture).ToString(CultureInfo.InvariantCulture);
        }
        catch (Exception)
        {
            return Convert.ToString(v, CultureInfo.InvariantCulture);
        }
    }

    private static string UnwrapMessage(Exception e)
    {
        Exception cur = e;
        int guard = 0;
        while (cur is TargetInvocationException && cur.InnerException != null && guard < 16)
        {
            cur = cur.InnerException;
            guard++;
        }
        if (cur == null)
        {
            return "";
        }
        return cur.Message;
    }

    private static string DecodeEneName(byte[] raw)
    {
        if (raw == null)
        {
            return "";
        }
        StringBuilder sb = new StringBuilder();
        for (int i = 0; i < raw.Length; i++)
        {
            byte b = raw[i];
            if (b == 0 || b == 0xFF)
            {
                break;
            }
            if (b < 0x80)
            {
                sb.Append((char)b);
            }
            else
            {
                sb.Append('\uFFFD');
            }
        }
        return sb.ToString().Trim();
    }

    private SuperioSnapshot BuildSuperioLocked()
    {
        SuperioSnapshot snap = new SuperioSnapshot();
        if (mbObj != null)
        {
            IHardware mb = (IHardware)mbObj;
            snap.Mb = mb.Name;
        }
        if (sioObj != null)
        {
            IHardware sio = (IHardware)sioObj;
            SortedDictionary<int, ChannelBuild> map = new SortedDictionary<int, ChannelBuild>();
            if (sio.Sensors != null)
            {
                foreach (ISensor s in sio.Sensors)
                {
                    if (s.SensorType != SensorType.Fan && s.SensorType != SensorType.Control)
                    {
                        continue;
                    }
                    int idx = s.Index;
                    ChannelBuild cb;
                    if (!map.TryGetValue(idx, out cb))
                    {
                        cb = new ChannelBuild();
                        cb.Idx = idx;
                        map[idx] = cb;
                    }
                    double val = 0.0;
                    if (s.Value.HasValue)
                    {
                        val = (double)s.Value.Value;
                    }
                    if (s.SensorType == SensorType.Fan)
                    {
                        cb.Rpm = val;
                        cb.FanName = s.Name;
                    }
                    else
                    {
                        cb.Pct = val;
                        cb.ControlName = s.Name;
                    }
                }
            }
            foreach (KeyValuePair<int, ChannelBuild> kv in map)
            {
                ChannelBuild cb = kv.Value;
                SuperioChannel ch = new SuperioChannel();
                ch.Idx = cb.Idx;
                ch.Rpm = cb.Rpm;
                ch.Pct = cb.Pct;
                if (cb.ControlName != null && cb.ControlName.Length > 0)
                {
                    ch.Name = cb.ControlName;
                }
                else if (cb.FanName != null && cb.FanName.Length > 0)
                {
                    ch.Name = cb.FanName;
                }
                else
                {
                    ch.Name = "Fan #" + (cb.Idx + 1).ToString(CultureInfo.InvariantCulture);
                }
                snap.Channels.Add(ch);
            }
        }
        return snap;
    }

    private static void CollectAll(object hwObj, List<object> list)
    {
        IHardware hw = (IHardware)hwObj;
        list.Add(hw);
        if (hw.SubHardware != null)
        {
            foreach (IHardware sub in hw.SubHardware)
            {
                CollectAll(sub, list);
            }
        }
    }

    private static bool IsDimm(object hwObj)
    {
        IHardware hw = (IHardware)hwObj;
        string ident = hw.Identifier == null ? "" : hw.Identifier.ToString().ToLowerInvariant();
        string name = hw.Name == null ? "" : hw.Name;
        if (ident.IndexOf("dimm", StringComparison.Ordinal) >= 0)
        {
            return true;
        }
        if (name.StartsWith("Total", StringComparison.Ordinal))
        {
            return false;
        }
        if (name.StartsWith("Virtual", StringComparison.Ordinal))
        {
            return false;
        }
        if (name.StartsWith("Generic", StringComparison.Ordinal))
        {
            return false;
        }
        return true;
    }

    private static bool Contains(string s, string part)
    {
        if (s == null)
        {
            return false;
        }
        return s.IndexOf(part, StringComparison.Ordinal) >= 0;
    }

    private static bool StartsWith(string s, string part)
    {
        if (s == null)
        {
            return false;
        }
        return s.StartsWith(part, StringComparison.Ordinal);
    }

    public void Close()
    {
        lock (sync)
        {
            if (fanTouched.Count > 0)
            {
                try
                {
                    FanRestoreLocked(true);
                }
                catch (Exception)
                {
                }
            }
            if (computerObj != null)
            {
                try
                {
                    ((Computer)computerObj).Close();
                }
                catch
                {
                }
                computerObj = null;
            }
            opened = false;
            mbObj = null;
            sioObj = null;
            fanOpen = false;
            fanFans.Clear();
            fanCtrls.Clear();
            eneDevices.Clear();
        }
    }

    public void Dispose()
    {
        Close();
    }
}

internal sealed class SensorService
{
    private readonly ILhmEngine engine;
    private readonly LineOut output;
    private readonly string lhmDir;
    private readonly TextWriter log;
    private readonly object stateLock = new object();
    private readonly ManualResetEventSlim stopEvent = new ManualResetEventSlim(false);
    private readonly SortedDictionary<string, SensorValue> values =
        new SortedDictionary<string, SensorValue>(StringComparer.Ordinal);
    private Thread worker;

    private double cpuInterval = 1.0;
    private double ramInterval = 10.0;
    private double storageInterval = 0.0;
    private bool ramEnabled = true;
    private bool ramActive = false;
    private bool kickFlag = false;
    private bool stOnceFlag = false;

    private bool ready = false;
    private string error = null;
    private double ramTs = 0.0;
    private double ramMs = 0.0;
    private double storageTs = 0.0;
    private double storageMs = 0.0;
    private List<DriveRecord> drives = new List<DriveRecord>();
    private SuperioSnapshot superio = new SuperioSnapshot();
    private long seqCpu = 0;
    private long seqRam = 0;
    private long seqStorage = 0;
    private int storageCounter = 0;

    public SensorService(ILhmEngine engine, LineOut output, string lhmDir, TextWriter log)
    {
        this.engine = engine;
        this.output = output;
        this.lhmDir = lhmDir;
        this.log = log;
    }

    public void Start()
    {
        worker = new Thread(new ThreadStart(Worker));
        worker.IsBackground = true;
        worker.Name = "sensors";
        worker.Start();
    }

    public void Stop()
    {
        stopEvent.Set();
        Thread t = worker;
        if (t != null && t.IsAlive && t != Thread.CurrentThread)
        {
            try
            {
                t.Join(2000);
            }
            catch
            {
            }
        }
    }

    private void Log(string message)
    {
        if (log == null)
        {
            return;
        }
        try
        {
            log.WriteLine(message);
            log.Flush();
        }
        catch
        {
        }
    }

    private const string MsgMissingLib =
        "Chưa có thư viện LHM (thư mục lhm). Chạy setup_sensors.ps1 / run.bat.";

    private const string MsgNeedAdmin =
        "Cần chạy app bằng quyền Administrator để đọc/điều khiển cảm biến phần cứng.";

    private static bool IsAdmin()
    {
        try
        {
            WindowsIdentity identity = WindowsIdentity.GetCurrent();
            WindowsPrincipal principal = new WindowsPrincipal(identity);
            return principal.IsInRole(WindowsBuiltInRole.Administrator);
        }
        catch (Exception)
        {
            return false;
        }
    }

    private void Worker()
    {
        bool opened = false;
        try
        {
            string dll = Path.Combine(lhmDir, "LibreHardwareMonitorLib.dll");
            if (!File.Exists(dll))
            {
                throw new Exception(MsgMissingLib);
            }
            if (!IsAdmin())
            {
                throw new Exception(MsgNeedAdmin);
            }
            bool ramAtOpen;
            lock (stateLock)
            {
                ramAtOpen = ramEnabled;
            }
            OpenInfo info = engine.Open(ramAtOpen);
            output.WriteLine(ReadyOkJson(info));
            Log("Tự đọc cảm biến OK: " + info.Cpus.ToString(CultureInfo.InvariantCulture) + " CPU, " +
                info.Mems.ToString(CultureInfo.InvariantCulture) + " nhóm RAM");
            SuperioSnapshot sio = SafeReadSuperio();
            lock (stateLock)
            {
                ready = true;
                if (sio != null)
                {
                    superio = sio;
                }
                EmitStateLocked();
            }
            opened = true;
        }
        catch (Exception e)
        {
            string msg = e.Message;
            lock (stateLock)
            {
                error = msg;
                ready = false;
            }
            output.WriteLine(ReadyFailJson(msg));
            Log("Tự đọc cảm biến: " + msg);
            lock (stateLock)
            {
                EmitStateLocked();
            }
        }
        if (opened)
        {
            RunLoop();
        }
        else
        {
            stopEvent.Wait();
        }
    }

    private static string ReadyOkJson(OpenInfo info)
    {
        StringBuilder sb = new StringBuilder();
        sb.Append("{\"event\":\"ready\",\"ok\":true,\"cpus\":");
        sb.Append(info.Cpus.ToString(CultureInfo.InvariantCulture));
        sb.Append(",\"mems\":");
        sb.Append(info.Mems.ToString(CultureInfo.InvariantCulture));
        sb.Append(",\"superio\":");
        sb.Append(info.HasSuperio ? "true" : "false");
        sb.Append('}');
        return sb.ToString();
    }

    private static string ReadyFailJson(string msg)
    {
        StringBuilder sb = new StringBuilder();
        sb.Append("{\"event\":\"ready\",\"ok\":false,\"error\":");
        JsonOut.WriteString(sb, msg);
        sb.Append('}');
        return sb.ToString();
    }

    private void RunLoop()
    {
        double nextCpu = 0.0;
        double nextRam = 0.0;
        double nextSto = 0.0;
        while (!stopEvent.IsSet)
        {
            double now = Mono.Now();
            try
            {
                bool doStorage;
                bool doClear = false;
                double intervalSnapshot;
                double stTs;
                bool stOnce;
                lock (stateLock)
                {
                    intervalSnapshot = storageInterval;
                    stTs = storageTs;
                    stOnce = stOnceFlag;
                    doStorage = stOnce || (intervalSnapshot > 0.0 && now >= nextSto);
                    if (doStorage)
                    {
                        stOnceFlag = false;
                    }
                    else if (intervalSnapshot <= 0.0 && stTs != 0.0 && now - stTs > 15.0)
                    {
                        doClear = true;
                    }
                }
                if (doStorage)
                {
                    double t0 = Mono.Now();
                    StorageResult sr = engine.ReadStorage();
                    double ms = (Mono.Now() - t0) * 1000.0;
                    SuperioSnapshot sio = SafeReadSuperio();
                    double stamp = Mono.Now();
                    double ivNow;
                    lock (stateLock)
                    {
                        PrunePrefixLocked("SSD / ");
                        if (sr != null)
                        {
                            foreach (DriveRecord d in sr.Drives)
                            {
                                if (d.Temp.HasValue)
                                {
                                    values["SSD / " + d.Name] = new SensorValue(d.Temp.Value, "\u00B0C");
                                }
                            }
                            drives = new List<DriveRecord>(sr.Drives);
                        }
                        else
                        {
                            drives = new List<DriveRecord>();
                        }
                        storageTs = stamp;
                        storageMs = ms;
                        seqStorage++;
                        storageCounter++;
                        if (sio != null)
                        {
                            superio = sio;
                        }
                        ivNow = storageInterval;
                        EmitStateLocked();
                        Monitor.PulseAll(stateLock);
                    }
                    nextSto = now + Math.Max(2.0, ivNow > 0.0 ? ivNow : 4.0);
                }
                else if (doClear)
                {
                    SuperioSnapshot sio = SafeReadSuperio();
                    lock (stateLock)
                    {
                        PrunePrefixLocked("SSD / ");
                        drives = new List<DriveRecord>();
                        storageTs = 0.0;
                        if (sio != null)
                        {
                            superio = sio;
                        }
                        EmitStateLocked();
                    }
                }
                if (now >= nextCpu)
                {
                    CpuResult cr = engine.ReadCpu();
                    SuperioSnapshot sio = SafeReadSuperio();
                    double ivNow;
                    lock (stateLock)
                    {
                        if (cr != null)
                        {
                            foreach (KeyValuePair<string, SensorValue> kv in cr.Values)
                            {
                                values[kv.Key] = kv.Value;
                            }
                        }
                        seqCpu++;
                        if (sio != null)
                        {
                            superio = sio;
                        }
                        ivNow = cpuInterval;
                        EmitStateLocked();
                    }
                    nextCpu = now + ivNow;
                }
                bool kick;
                lock (stateLock)
                {
                    kick = kickFlag;
                    if (kick)
                    {
                        kickFlag = false;
                    }
                }
                if (kick)
                {
                    nextRam = 0.0;
                }
                bool ramDue;
                bool smbus;
                lock (stateLock)
                {
                    ramDue = ramEnabled && now >= nextRam;
                    smbus = ramActive;
                }
                if (ramDue)
                {
                    double t0 = Mono.Now();
                    RamResult rr = engine.ReadRam(smbus);
                    double ms = (Mono.Now() - t0) * 1000.0;
                    SuperioSnapshot sio = SafeReadSuperio();
                    double stamp = Mono.Now();
                    double ivNow;
                    lock (stateLock)
                    {
                        PrunePrefixLocked("RAM / ");
                        if (rr != null)
                        {
                            foreach (KeyValuePair<string, SensorValue> kv in rr.Values)
                            {
                                values[kv.Key] = kv.Value;
                            }
                            if (rr.Touched)
                            {
                                ramTs = stamp;
                                ramMs = ms;
                                seqRam++;
                            }
                        }
                        if (sio != null)
                        {
                            superio = sio;
                        }
                        ivNow = ramInterval;
                        EmitStateLocked();
                    }
                    nextRam = now + ivNow;
                }
            }
            catch (Exception e)
            {
                SetError(e);
            }
            stopEvent.Wait(250);
        }
    }

    private SuperioSnapshot SafeReadSuperio()
    {
        try
        {
            return engine.ReadSuperio();
        }
        catch (Exception)
        {
            return null;
        }
    }

    private void SetError(Exception e)
    {
        string msg = e == null ? "Lỗi không xác định" : e.Message;
        lock (stateLock)
        {
            bool changed = (error != msg);
            error = msg;
            if (changed)
            {
                EmitStateLocked();
            }
        }
    }

    private void PrunePrefixLocked(string prefix)
    {
        List<string> remove = new List<string>();
        foreach (string k in values.Keys)
        {
            if (k.StartsWith(prefix, StringComparison.Ordinal))
            {
                remove.Add(k);
            }
        }
        for (int i = 0; i < remove.Count; i++)
        {
            values.Remove(remove[i]);
        }
    }

    private void EmitStateLocked()
    {
        StringBuilder sb = new StringBuilder(2048);
        sb.Append("{\"event\":\"state\",\"state\":");
        AppendStateLocked(sb);
        sb.Append('}');
        output.WriteLine(sb.ToString());
    }

    private void AppendStateLocked(StringBuilder sb)
    {
        sb.Append('{');
        sb.Append("\"ready\":");
        sb.Append(ready ? "true" : "false");
        sb.Append(",\"error\":");
        JsonOut.WriteString(sb, error);
        sb.Append(",\"values\":{");
        bool first = true;
        foreach (KeyValuePair<string, SensorValue> kv in values)
        {
            if (!first)
            {
                sb.Append(',');
            }
            first = false;
            JsonOut.WriteString(sb, kv.Key);
            sb.Append(':');
            sb.Append('[');
            JsonOut.WriteNumber(sb, kv.Value.Value);
            sb.Append(',');
            JsonOut.WriteString(sb, kv.Value.Unit);
            sb.Append(']');
        }
        sb.Append("},\"ram\":{\"ago\":");
        if (ramTs != 0.0)
        {
            JsonOut.WriteNumber(sb, Mono.Now() - ramTs);
        }
        else
        {
            sb.Append("null");
        }
        sb.Append(",\"ms\":");
        JsonOut.WriteNumber(sb, Math.Round(ramMs, 1));
        sb.Append(",\"interval\":");
        JsonOut.WriteNumber(sb, ramInterval);
        sb.Append(",\"active\":");
        sb.Append(ramActive ? "true" : "false");
        sb.Append("},\"storage\":{\"drives\":[");
        for (int i = 0; i < drives.Count; i++)
        {
            if (i > 0)
            {
                sb.Append(',');
            }
            AppendDriveLocked(sb, drives[i]);
        }
        sb.Append("],\"age\":");
        if (storageTs != 0.0)
        {
            JsonOut.WriteNumber(sb, Mono.Now() - storageTs);
        }
        else
        {
            sb.Append("null");
        }
        sb.Append(",\"read_ms\":");
        JsonOut.WriteNumber(sb, Math.Round(storageMs, 1));
        sb.Append(",\"on\":");
        sb.Append(storageInterval > 0.0 ? "true" : "false");
        sb.Append("},\"superio\":");
        AppendSuperioLocked(sb);
        sb.Append(",\"seq\":{\"cpu\":");
        sb.Append(seqCpu.ToString(CultureInfo.InvariantCulture));
        sb.Append(",\"ram\":");
        sb.Append(seqRam.ToString(CultureInfo.InvariantCulture));
        sb.Append(",\"storage\":");
        sb.Append(seqStorage.ToString(CultureInfo.InvariantCulture));
        sb.Append("}}");
    }

    private static void AppendDriveLocked(StringBuilder sb, DriveRecord d)
    {
        sb.Append("{\"id\":");
        JsonOut.WriteString(sb, d.Id);
        sb.Append(",\"name\":");
        JsonOut.WriteString(sb, d.Name);
        sb.Append(",\"idx\":");
        sb.Append(d.Idx.ToString(CultureInfo.InvariantCulture));
        sb.Append(",\"kind\":");
        JsonOut.WriteString(sb, d.Kind);
        sb.Append(",\"temp\":");
        JsonOut.WriteNumberOrNull(sb, d.Temp);
        sb.Append(",\"health\":");
        JsonOut.WriteNumberOrNull(sb, d.Health);
        sb.Append(",\"spare\":");
        JsonOut.WriteNumberOrNull(sb, d.Spare);
        sb.Append(",\"used_pct\":");
        JsonOut.WriteNumberOrNull(sb, d.UsedPct);
        sb.Append(",\"written_gb\":");
        JsonOut.WriteNumberOrNull(sb, d.WrittenGb);
        sb.Append(",\"read_gb\":");
        JsonOut.WriteNumberOrNull(sb, d.ReadGb);
        sb.Append(",\"r_bps\":");
        JsonOut.WriteNumberOrNull(sb, d.RBps);
        sb.Append(",\"w_bps\":");
        JsonOut.WriteNumberOrNull(sb, d.WBps);
        sb.Append(",\"activity\":");
        JsonOut.WriteNumberOrNull(sb, d.Activity);
        sb.Append('}');
    }

    private void AppendSuperioLocked(StringBuilder sb)
    {
        sb.Append("{\"mb\":");
        JsonOut.WriteString(sb, superio == null ? null : superio.Mb);
        sb.Append(",\"channels\":[");
        if (superio != null)
        {
            for (int i = 0; i < superio.Channels.Count; i++)
            {
                if (i > 0)
                {
                    sb.Append(',');
                }
                SuperioChannel ch = superio.Channels[i];
                sb.Append("{\"idx\":");
                sb.Append(ch.Idx.ToString(CultureInfo.InvariantCulture));
                sb.Append(",\"name\":");
                JsonOut.WriteString(sb, ch.Name);
                sb.Append(",\"rpm\":");
                JsonOut.WriteNumber(sb, ch.Rpm);
                sb.Append(",\"pct\":");
                JsonOut.WriteNumber(sb, ch.Pct);
                sb.Append('}');
            }
        }
        sb.Append("]}");
    }

    public SetSnapshot ApplySet(bool? ramActive, bool? ramEnabled, double? storageInterval,
        double? cpuInterval, double? ramInterval)
    {
        SetSnapshot snap = new SetSnapshot();
        lock (stateLock)
        {
            if (ramActive.HasValue)
            {
                bool na = ramActive.Value;
                if (na && !this.ramActive)
                {
                    kickFlag = true;
                }
                this.ramActive = na;
            }
            if (ramEnabled.HasValue)
            {
                this.ramEnabled = ramEnabled.Value;
            }
            if (storageInterval.HasValue)
            {
                double v = storageInterval.Value;
                if (v < 0.0)
                {
                    v = 0.0;
                }
                this.storageInterval = v;
            }
            if (cpuInterval.HasValue)
            {
                double v = cpuInterval.Value;
                if (v < 0.5)
                {
                    v = 0.5;
                }
                this.cpuInterval = v;
            }
            if (ramInterval.HasValue)
            {
                double v = ramInterval.Value;
                if (v < 2.0)
                {
                    v = 2.0;
                }
                this.ramInterval = v;
            }
            snap.RamActive = this.ramActive;
            snap.RamEnabled = this.ramEnabled;
            snap.StorageInterval = this.storageInterval;
            snap.CpuInterval = this.cpuInterval;
            snap.RamInterval = this.ramInterval;
        }
        snap.StorageOn = snap.StorageInterval > 0.0;
        return snap;
    }

    public bool StorageOnce(double timeout)
    {
        int oldCounter;
        lock (stateLock)
        {
            if (!ready)
            {
                return false;
            }
            oldCounter = storageCounter;
            stOnceFlag = true;
        }
        if (timeout <= 0.0)
        {
            return false;
        }
        double end = Mono.Now() + timeout;
        lock (stateLock)
        {
            while (storageCounter == oldCounter)
            {
                double remainMs = (end - Mono.Now()) * 1000.0;
                if (remainMs <= 0.0)
                {
                    break;
                }
                int waitMs = (int)Math.Ceiling(remainMs);
                if (waitMs > 30000)
                {
                    waitMs = 30000;
                }
                if (waitMs < 1)
                {
                    waitMs = 1;
                }
                Monitor.Wait(stateLock, waitMs);
            }
            return storageCounter != oldCounter;
        }
    }

    public string SnapshotState()
    {
        lock (stateLock)
        {
            StringBuilder sb = new StringBuilder(2048);
            AppendStateLocked(sb);
            return sb.ToString();
        }
    }

    public bool TryReprobe(out string superioJson, out string err)
    {
        superioJson = null;
        err = null;
        bool can;
        string curErr;
        lock (stateLock)
        {
            can = ready;
            curErr = error;
        }
        if (!can)
        {
            err = curErr != null ? curErr : "Chưa mở được thư viện LHM.";
            return false;
        }
        SuperioSnapshot sio;
        try
        {
            sio = engine.Reprobe();
        }
        catch (Exception e)
        {
            err = e.Message;
            lock (stateLock)
            {
                error = err;
            }
            return false;
        }
        lock (stateLock)
        {
            if (sio != null)
            {
                superio = sio;
            }
            EmitStateLocked();
            StringBuilder sb = new StringBuilder();
            AppendSuperioLocked(sb);
            superioJson = sb.ToString();
        }
        return true;
    }
}

internal static class Resolver
{
    public static string Dir;

    public static Assembly Resolve(object sender, ResolveEventArgs args)
    {
        try
        {
            string simple = new AssemblyName(args.Name).Name;
            if (string.IsNullOrEmpty(simple))
            {
                return null;
            }
            string path = Path.Combine(Dir, simple + ".dll");
            if (File.Exists(path))
            {
                return Assembly.LoadFrom(path);
            }
        }
        catch (Exception)
        {
        }
        return null;
    }
}

internal static class Program
{
    private static string ResolveLhmDir(string[] args)
    {
        string exeDir = AppDomain.CurrentDomain.BaseDirectory;
        if (args != null)
        {
            for (int i = 0; i < args.Length; i++)
            {
                if (args[i] == "--lhm" && i + 1 < args.Length)
                {
                    return args[i + 1];
                }
                if (args[i] != null && args[i].StartsWith("--lhm=", StringComparison.Ordinal))
                {
                    return args[i].Substring("--lhm=".Length);
                }
            }
        }
        string cand = Path.Combine(exeDir, "lhm");
        if (File.Exists(Path.Combine(cand, "LibreHardwareMonitorLib.dll")))
        {
            return cand;
        }
        string cwd = Directory.GetCurrentDirectory();
        string cand2 = Path.Combine(cwd, "lhm");
        if (File.Exists(Path.Combine(cand2, "LibreHardwareMonitorLib.dll")))
        {
            return cand2;
        }
        return cand;
    }

    private static string ExtractIdJson(Dictionary<string, object> obj)
    {
        object v;
        if (!obj.TryGetValue("id", out v))
        {
            return "null";
        }
        if (v == null)
        {
            return "null";
        }
        string s = v as string;
        if (s != null)
        {
            StringBuilder sb = new StringBuilder();
            JsonOut.WriteString(sb, s);
            return sb.ToString();
        }
        JsonNumber n = v as JsonNumber;
        if (n != null)
        {
            return n.Raw;
        }
        return "null";
    }

    private static string GetStringField(Dictionary<string, object> obj, string name)
    {
        object v;
        if (!obj.TryGetValue(name, out v))
        {
            return null;
        }
        return v as string;
    }

    private static bool ReadOptBool(Dictionary<string, object> obj, string name, out bool? value, out string err)
    {
        value = null;
        err = null;
        object v;
        if (!obj.TryGetValue(name, out v))
        {
            return true;
        }
        if (v == null)
        {
            return true;
        }
        if (v is bool)
        {
            value = (bool)v;
            return true;
        }
        err = "Tham số không hợp lệ: " + name;
        return false;
    }

    private static bool ReadOptNumber(Dictionary<string, object> obj, string name, out double? value, out string err)
    {
        value = null;
        err = null;
        object v;
        if (!obj.TryGetValue(name, out v))
        {
            return true;
        }
        if (v == null)
        {
            return true;
        }
        JsonNumber n = v as JsonNumber;
        if (n != null)
        {
            if (double.IsNaN(n.Value) || double.IsInfinity(n.Value))
            {
                err = "Tham số không hợp lệ: " + name;
                return false;
            }
            value = n.Value;
            return true;
        }
        err = "Tham số không hợp lệ: " + name;
        return false;
    }

    private static bool TryGetIntValue(object v, out int value)
    {
        value = 0;
        JsonNumber n = v as JsonNumber;
        if (n == null)
        {
            return false;
        }
        double d = n.Value;
        if (double.IsNaN(d) || double.IsInfinity(d))
        {
            return false;
        }
        if (d < -2147483648.0 || d > 2147483647.0)
        {
            return false;
        }
        if (Math.Truncate(d) != d)
        {
            return false;
        }
        value = (int)d;
        return true;
    }

    private static bool ReadRequiredInt(Dictionary<string, object> obj, string name, out int value, out string err)
    {
        value = 0;
        err = null;
        object v;
        if (!obj.TryGetValue(name, out v) || v == null)
        {
            err = "Thiếu tham số: " + name;
            return false;
        }
        if (!TryGetIntValue(v, out value))
        {
            err = "Tham số không hợp lệ: " + name;
            return false;
        }
        return true;
    }

    private static bool ReadRequiredNumber(Dictionary<string, object> obj, string name, out double value, out string err)
    {
        value = 0.0;
        err = null;
        object v;
        if (!obj.TryGetValue(name, out v) || v == null)
        {
            err = "Thiếu tham số: " + name;
            return false;
        }
        JsonNumber n = v as JsonNumber;
        if (n == null)
        {
            err = "Tham số không hợp lệ: " + name;
            return false;
        }
        if (double.IsNaN(n.Value) || double.IsInfinity(n.Value))
        {
            err = "Tham số không hợp lệ: " + name;
            return false;
        }
        value = n.Value;
        return true;
    }

    private static bool ReadEneRegs(Dictionary<string, object> obj, out List<int> regs, out string err)
    {
        regs = new List<int>();
        err = null;
        object v;
        if (!obj.TryGetValue("regs", out v) || v == null)
        {
            err = "Thiếu tham số: regs";
            return false;
        }
        List<object> arr = v as List<object>;
        if (arr == null)
        {
            err = "Tham số không hợp lệ: regs";
            return false;
        }
        if (arr.Count == 0)
        {
            err = "Danh sách regs rỗng.";
            return false;
        }
        if (arr.Count > 256)
        {
            err = "Danh sách regs quá lớn (tối đa 256).";
            return false;
        }
        for (int i = 0; i < arr.Count; i++)
        {
            int reg;
            if (!TryGetIntValue(arr[i], out reg))
            {
                err = "Thanh ghi không hợp lệ tại vị trí " + i.ToString(CultureInfo.InvariantCulture) + ".";
                return false;
            }
            if (!WriteSafety.IsValidEneReg(reg))
            {
                err = "Thanh ghi không hợp lệ tại vị trí " + i.ToString(CultureInfo.InvariantCulture) + " (0..65535).";
                return false;
            }
            regs.Add(reg);
        }
        return true;
    }

    private static bool ReadEneWrites(Dictionary<string, object> obj, out List<EneWriteItem> writes, out string err)
    {
        writes = new List<EneWriteItem>();
        err = null;
        object v;
        if (!obj.TryGetValue("writes", out v) || v == null)
        {
            err = "Thiếu tham số: writes";
            return false;
        }
        List<object> arr = v as List<object>;
        if (arr == null)
        {
            err = "Tham số không hợp lệ: writes";
            return false;
        }
        if (arr.Count == 0)
        {
            err = "Danh sách writes rỗng.";
            return false;
        }
        if (arr.Count > 1024)
        {
            err = "Danh sách writes quá lớn (tối đa 1024).";
            return false;
        }
        for (int i = 0; i < arr.Count; i++)
        {
            List<object> pair = arr[i] as List<object>;
            if (pair == null || pair.Count != 2)
            {
                err = "Phần tử writes không hợp lệ tại vị trí " + i.ToString(CultureInfo.InvariantCulture) + ".";
                return false;
            }
            int reg;
            int val;
            if (!TryGetIntValue(pair[0], out reg) || !TryGetIntValue(pair[1], out val))
            {
                err = "Phần tử writes không hợp lệ tại vị trí " + i.ToString(CultureInfo.InvariantCulture) + ".";
                return false;
            }
            if (!WriteSafety.IsValidEneReg(reg))
            {
                err = "Thanh ghi không hợp lệ tại vị trí " + i.ToString(CultureInfo.InvariantCulture) + " (0..65535).";
                return false;
            }
            if (!WriteSafety.IsValidEneValue(val))
            {
                err = "Giá trị không hợp lệ tại vị trí " + i.ToString(CultureInfo.InvariantCulture) + " (0..255).";
                return false;
            }
            if (WriteSafety.IsForbiddenEneWrite(reg, val))
            {
                err = "Từ chối ghi 0xAA vào 0x80A0 (lệnh ghi flash).";
                return false;
            }
            EneWriteItem it = new EneWriteItem();
            it.Reg = reg;
            it.Value = val;
            writes.Add(it);
        }
        return true;
    }

    private static string ErrorLine(string idJson, string error)
    {
        StringBuilder sb = new StringBuilder();
        sb.Append("{\"id\":");
        sb.Append(idJson);
        sb.Append(",\"ok\":false,\"error\":");
        JsonOut.WriteString(sb, error);
        sb.Append('}');
        return sb.ToString();
    }

    private const string MsgDenyFan =
        "Chưa được phép ghi quạt (thiếu --allow-write fan).";

    private const string MsgDenyRamLed =
        "Chưa được phép ghi LED RAM (thiếu --allow-write ram-led).";

    private static string HandleFanOpen(ILhmEngine engine, Dictionary<string, object> obj, string idJson)
    {
        bool? rp;
        string err;
        if (!ReadOptBool(obj, "reprobe", out rp, out err))
        {
            return ErrorLine(idJson, err);
        }
        bool reprobe = rp.HasValue && rp.Value;
        FanOpenInfo info = engine.FanOpen(reprobe);
        StringBuilder sb = new StringBuilder();
        sb.Append("{\"id\":");
        sb.Append(idJson);
        sb.Append(",\"ok\":true,\"name\":");
        JsonOut.WriteString(sb, info.Name);
        sb.Append(",\"count\":");
        sb.Append(info.Count.ToString(CultureInfo.InvariantCulture));
        sb.Append('}');
        return sb.ToString();
    }

    private static string HandleFanList(ILhmEngine engine, string idJson)
    {
        bool open = engine.FanIsOpen();
        List<FanChannelInfo> channels = engine.FanSnapshot();
        if (!open)
        {
            channels = new List<FanChannelInfo>();
        }
        StringBuilder sb = new StringBuilder();
        sb.Append("{\"id\":");
        sb.Append(idJson);
        sb.Append(",\"ok\":true,\"open\":");
        sb.Append(open ? "true" : "false");
        sb.Append(",\"channels\":[");
        for (int i = 0; i < channels.Count; i++)
        {
            if (i > 0)
            {
                sb.Append(',');
            }
            FanChannelInfo ch = channels[i];
            sb.Append("{\"id\":");
            JsonOut.WriteString(sb, ch.Id);
            sb.Append(",\"idx\":");
            sb.Append(ch.Idx.ToString(CultureInfo.InvariantCulture));
            sb.Append(",\"hw_name\":");
            JsonOut.WriteString(sb, ch.HwName);
            sb.Append(",\"rpm\":");
            JsonOut.WriteNumber(sb, ch.Rpm);
            sb.Append(",\"pwm\":");
            JsonOut.WriteNumber(sb, ch.Pwm);
            sb.Append(",\"ctrl_mode\":");
            JsonOut.WriteString(sb, ch.CtrlMode);
            sb.Append(",\"has_ctrl\":");
            sb.Append(ch.HasCtrl ? "true" : "false");
            sb.Append('}');
        }
        sb.Append("]}");
        return sb.ToString();
    }

    private static string HandleFanSetPwm(ILhmEngine engine, Dictionary<string, object> obj,
        string idJson, WritePermissions perms)
    {
        if (perms == null || !perms.Fan)
        {
            return ErrorLine(idJson, MsgDenyFan);
        }
        int idx;
        string err;
        if (!ReadRequiredInt(obj, "idx", out idx, out err))
        {
            return ErrorLine(idJson, err);
        }
        double pct;
        if (!ReadRequiredNumber(obj, "pct", out pct, out err))
        {
            return ErrorLine(idJson, err);
        }
        double clamped;
        if (!WriteSafety.TryClampPwm(pct, out clamped))
        {
            return ErrorLine(idJson, "Tham số không hợp lệ: pct");
        }
        bool written = engine.FanSetPwm(idx, clamped);
        StringBuilder sb = new StringBuilder();
        sb.Append("{\"id\":");
        sb.Append(idJson);
        sb.Append(",\"ok\":true,\"written\":");
        sb.Append(written ? "true" : "false");
        sb.Append('}');
        return sb.ToString();
    }

    private static string HandleFanBios(ILhmEngine engine, Dictionary<string, object> obj,
        string idJson, WritePermissions perms)
    {
        if (perms == null || !perms.Fan)
        {
            return ErrorLine(idJson, MsgDenyFan);
        }
        int idx;
        string err;
        if (!ReadRequiredInt(obj, "idx", out idx, out err))
        {
            return ErrorLine(idJson, err);
        }
        bool written = engine.FanSetBios(idx);
        StringBuilder sb = new StringBuilder();
        sb.Append("{\"id\":");
        sb.Append(idJson);
        sb.Append(",\"ok\":true,\"written\":");
        sb.Append(written ? "true" : "false");
        sb.Append('}');
        return sb.ToString();
    }

    private static string HandleFanRestore(ILhmEngine engine, Dictionary<string, object> obj,
        string idJson, WritePermissions perms)
    {
        if (perms == null || !perms.Fan)
        {
            return ErrorLine(idJson, MsgDenyFan);
        }
        bool? ot;
        string err;
        if (!ReadOptBool(obj, "only_touched", out ot, out err))
        {
            return ErrorLine(idJson, err);
        }
        bool onlyTouched = ot.HasValue && ot.Value;
        int restored = engine.FanRestore(onlyTouched);
        StringBuilder sb = new StringBuilder();
        sb.Append("{\"id\":");
        sb.Append(idJson);
        sb.Append(",\"ok\":true,\"restored\":");
        sb.Append(restored.ToString(CultureInfo.InvariantCulture));
        sb.Append('}');
        return sb.ToString();
    }

    private static string HandleEneDetect(ILhmEngine engine, string idJson, WritePermissions perms)
    {
        if (perms == null || !perms.RamLed)
        {
            return ErrorLine(idJson, MsgDenyRamLed);
        }
        List<EneDevice> devices = engine.EneDetect();
        StringBuilder sb = new StringBuilder();
        sb.Append("{\"id\":");
        sb.Append(idJson);
        sb.Append(",\"ok\":true,\"devices\":[");
        for (int i = 0; i < devices.Count; i++)
        {
            if (i > 0)
            {
                sb.Append(',');
            }
            EneDevice d = devices[i];
            sb.Append("{\"bus_port\":");
            sb.Append(d.BusPort.ToString(CultureInfo.InvariantCulture));
            sb.Append(",\"addr\":");
            sb.Append(d.Addr.ToString(CultureInfo.InvariantCulture));
            sb.Append(",\"name\":");
            JsonOut.WriteString(sb, d.Name);
            sb.Append(",\"leds\":");
            sb.Append(d.Leds.ToString(CultureInfo.InvariantCulture));
            sb.Append('}');
        }
        sb.Append("]}");
        return sb.ToString();
    }

    private static string HandleEneRead(ILhmEngine engine, Dictionary<string, object> obj,
        string idJson, WritePermissions perms)
    {
        if (perms == null || !perms.RamLed)
        {
            return ErrorLine(idJson, MsgDenyRamLed);
        }
        int busPort;
        int addr;
        string err;
        if (!ReadRequiredInt(obj, "bus_port", out busPort, out err))
        {
            return ErrorLine(idJson, err);
        }
        if (!ReadRequiredInt(obj, "addr", out addr, out err))
        {
            return ErrorLine(idJson, err);
        }
        List<int> regs;
        if (!ReadEneRegs(obj, out regs, out err))
        {
            return ErrorLine(idJson, err);
        }
        List<int> values = engine.EneRead(busPort, addr, regs);
        StringBuilder sb = new StringBuilder();
        sb.Append("{\"id\":");
        sb.Append(idJson);
        sb.Append(",\"ok\":true,\"values\":[");
        for (int i = 0; i < values.Count; i++)
        {
            if (i > 0)
            {
                sb.Append(',');
            }
            sb.Append(values[i].ToString(CultureInfo.InvariantCulture));
        }
        sb.Append("]}");
        return sb.ToString();
    }

    private static string HandleEneWrite(ILhmEngine engine, Dictionary<string, object> obj,
        string idJson, WritePermissions perms)
    {
        if (perms == null || !perms.RamLed)
        {
            return ErrorLine(idJson, MsgDenyRamLed);
        }
        int busPort;
        int addr;
        string err;
        if (!ReadRequiredInt(obj, "bus_port", out busPort, out err))
        {
            return ErrorLine(idJson, err);
        }
        if (!ReadRequiredInt(obj, "addr", out addr, out err))
        {
            return ErrorLine(idJson, err);
        }
        List<EneWriteItem> writes;
        if (!ReadEneWrites(obj, out writes, out err))
        {
            return ErrorLine(idJson, err);
        }
        int count = engine.EneWrite(busPort, addr, writes);
        StringBuilder sb = new StringBuilder();
        sb.Append("{\"id\":");
        sb.Append(idJson);
        sb.Append(",\"ok\":true,\"count\":");
        sb.Append(count.ToString(CultureInfo.InvariantCulture));
        sb.Append('}');
        return sb.ToString();
    }

    private static int Main(string[] args)
    {
        UTF8Encoding utf8 = new UTF8Encoding(false);
        StreamWriter outWriter = new StreamWriter(Console.OpenStandardOutput(), utf8);
        outWriter.AutoFlush = true;
        outWriter.NewLine = "\n";
        StreamWriter errWriter = new StreamWriter(Console.OpenStandardError(), utf8);
        errWriter.AutoFlush = true;
        errWriter.NewLine = "\n";
        LineOut output = new LineOut(outWriter);
        string lhmDir = ResolveLhmDir(args);
        try
        {
            lhmDir = Path.GetFullPath(lhmDir);
        }
        catch (Exception)
        {
        }
        Resolver.Dir = lhmDir;
        AppDomain.CurrentDomain.AssemblyResolve += Resolver.Resolve;
        ILhmEngine engine = new LhmEngine(lhmDir);
        SensorService service = new SensorService(engine, output, lhmDir, errWriter);
        WritePermissions perms = WritePermissions.Parse(args);
        StreamReader input = null;
        try
        {
            service.Start();
            input = new StreamReader(Console.OpenStandardInput(), utf8, true);
            Serve(engine, service, perms, output, input);
        }
        finally
        {
            try
            {
                service.Stop();
            }
            catch (Exception)
            {
            }
            try
            {
                engine.FanRestore(true);
            }
            catch (Exception)
            {
            }
            try
            {
                engine.Close();
            }
            catch (Exception)
            {
            }
            try
            {
                outWriter.Flush();
            }
            catch (Exception)
            {
            }
            if (input != null)
            {
                try
                {
                    input.Dispose();
                }
                catch (Exception)
                {
                }
            }
        }
        return 0;
    }

    private static void Serve(ILhmEngine engine, SensorService service, WritePermissions perms,
        LineOut output, StreamReader input)
    {
        bool quitting = false;
        while (!quitting)
        {
            string line;
            try
            {
                line = input.ReadLine();
            }
            catch (Exception)
            {
                line = null;
            }
            if (line == null)
            {
                break;
            }
            if (line.Trim().Length == 0)
            {
                continue;
            }
            object parsed;
            try
            {
                parsed = JsonParser.ParseText(line);
            }
            catch (Exception)
            {
                output.WriteLine(ErrorLine("null", "JSON không hợp lệ"));
                continue;
            }
            Dictionary<string, object> obj = parsed as Dictionary<string, object>;
            if (obj == null)
            {
                output.WriteLine(ErrorLine("null", "JSON không hợp lệ"));
                continue;
            }
            string idJson = ExtractIdJson(obj);
            string cmd = GetStringField(obj, "cmd");
            try
            {
                if (cmd == "ping")
                {
                    output.WriteLine("{\"id\":" + idJson + ",\"ok\":true,\"proto\":1}");
                }
                else if (cmd == "set")
                {
                    bool? ra = null;
                    bool? re = null;
                    double? si = null;
                    double? ci = null;
                    double? ri = null;
                    string err = null;
                    bool ok = ReadOptBool(obj, "ram_active", out ra, out err);
                    if (ok)
                    {
                        ok = ReadOptBool(obj, "ram_enabled", out re, out err);
                    }
                    if (ok)
                    {
                        ok = ReadOptNumber(obj, "storage_interval", out si, out err);
                    }
                    if (ok)
                    {
                        ok = ReadOptNumber(obj, "cpu_interval", out ci, out err);
                    }
                    if (ok)
                    {
                        ok = ReadOptNumber(obj, "ram_interval", out ri, out err);
                    }
                    if (!ok)
                    {
                        output.WriteLine(ErrorLine(idJson, err));
                    }
                    else
                    {
                        SetSnapshot snap = service.ApplySet(ra, re, si, ci, ri);
                        StringBuilder sb = new StringBuilder();
                        sb.Append("{\"id\":");
                        sb.Append(idJson);
                        sb.Append(",\"ok\":true,\"ram_active\":");
                        sb.Append(snap.RamActive ? "true" : "false");
                        sb.Append(",\"ram_enabled\":");
                        sb.Append(snap.RamEnabled ? "true" : "false");
                        sb.Append(",\"storage_interval\":");
                        JsonOut.WriteNumber(sb, snap.StorageInterval);
                        sb.Append(",\"cpu_interval\":");
                        JsonOut.WriteNumber(sb, snap.CpuInterval);
                        sb.Append(",\"ram_interval\":");
                        JsonOut.WriteNumber(sb, snap.RamInterval);
                        sb.Append(",\"storage_on\":");
                        sb.Append(snap.StorageOn ? "true" : "false");
                        sb.Append('}');
                        output.WriteLine(sb.ToString());
                    }
                }
                else if (cmd == "storage_once")
                {
                    double? to = null;
                    string err = null;
                    if (!ReadOptNumber(obj, "timeout", out to, out err))
                    {
                        output.WriteLine(ErrorLine(idJson, err));
                    }
                    else
                    {
                        double timeout = to.HasValue ? to.Value : 3.0;
                        if (timeout < 0.0)
                        {
                            timeout = 0.0;
                        }
                        if (timeout > 30.0)
                        {
                            timeout = 30.0;
                        }
                        bool done = service.StorageOnce(timeout);
                        StringBuilder sb = new StringBuilder();
                        sb.Append("{\"id\":");
                        sb.Append(idJson);
                        sb.Append(",\"ok\":true,\"done\":");
                        sb.Append(done ? "true" : "false");
                        sb.Append('}');
                        output.WriteLine(sb.ToString());
                    }
                }
                else if (cmd == "reprobe")
                {
                    string superioJson;
                    string err;
                    bool ok = service.TryReprobe(out superioJson, out err);
                    if (!ok)
                    {
                        output.WriteLine(ErrorLine(idJson, err == null ? "Không quét lại được SuperIO." : err));
                    }
                    else
                    {
                        output.WriteLine("{\"id\":" + idJson + ",\"ok\":true,\"superio\":" + superioJson + "}");
                    }
                }
                else if (cmd == "snapshot")
                {
                    string st = service.SnapshotState();
                    output.WriteLine("{\"id\":" + idJson + ",\"ok\":true,\"state\":" + st + "}");
                }
                else if (cmd == "fan_open")
                {
                    output.WriteLine(HandleFanOpen(engine, obj, idJson));
                }
                else if (cmd == "fan_list")
                {
                    output.WriteLine(HandleFanList(engine, idJson));
                }
                else if (cmd == "fan_set_pwm")
                {
                    output.WriteLine(HandleFanSetPwm(engine, obj, idJson, perms));
                }
                else if (cmd == "fan_bios")
                {
                    output.WriteLine(HandleFanBios(engine, obj, idJson, perms));
                }
                else if (cmd == "fan_restore")
                {
                    output.WriteLine(HandleFanRestore(engine, obj, idJson, perms));
                }
                else if (cmd == "ene_detect")
                {
                    output.WriteLine(HandleEneDetect(engine, idJson, perms));
                }
                else if (cmd == "ene_read")
                {
                    output.WriteLine(HandleEneRead(engine, obj, idJson, perms));
                }
                else if (cmd == "ene_write")
                {
                    output.WriteLine(HandleEneWrite(engine, obj, idJson, perms));
                }
                else if (cmd == "quit")
                {
                    output.WriteLine("{\"id\":" + idJson + ",\"ok\":true}");
                    quitting = true;
                }
                else
                {
                    string name = cmd == null ? "" : cmd;
                    output.WriteLine(ErrorLine(idJson, "Lệnh không hỗ trợ: " + name));
                }
            }
            catch (Exception e)
            {
                output.WriteLine(ErrorLine(idJson, e.Message));
            }
        }
    }
}
