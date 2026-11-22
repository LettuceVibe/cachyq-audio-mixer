// W2 step 1: the spike's test tool. Not shipped; cachyq-vadctl replaces it.
//
// Usage: spiketool <step>...   steps run in order, in one process:
//   open                 open the control interface (kept until exit)
//   open2                try a second open, print the error
//   create r|c KEY NAME  create an endpoint, print its number
//   map N                map endpoint N, touch its first and last byte
//   remove N             remove endpoint N
//   status N             print endpoint N's status
//   log                  drain and print the driver's log
//   list                 print every audio endpoint Windows knows, in every state
//   play NAME MS         play a 1 kHz sine into the endpoint whose name contains NAME
//   rec NAME MS          record from the endpoint whose name contains NAME
//   wait MS              sleep
//   hang                 sleep for ever (to be killed)

#include <windows.h>
#include <initguid.h>
#include <setupapi.h>
#include <mmdeviceapi.h>
#include <audioclient.h>
#include <functiondiscoverykeys_devpkey.h>
#include <ks.h>
#include <ksmedia.h>
#include <cmath>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <string>

DEFINE_GUID(GUID_DEVINTERFACE_CACHYQVAD_CONTROL,
    0x0992665f, 0xa2ec, 0x4133, 0xac, 0x37, 0xcf, 0x29, 0x6e, 0xc5, 0x82, 0x78);

#define VAD_IOCTL(n) CTL_CODE(0xC51A, 0x800 + (n), METHOD_BUFFERED, FILE_ANY_ACCESS)
#define IOCTL_SPIKE_CREATE VAD_IOCTL(1)
#define IOCTL_SPIKE_MAP    VAD_IOCTL(2)
#define IOCTL_SPIKE_REMOVE VAD_IOCTL(3)
#define IOCTL_SPIKE_STATUS VAD_IOCTL(5)
#define IOCTL_SPIKE_LOG    VAD_IOCTL(0x40)

#pragma pack(push, 8)
struct SpikeName { USHORT Len; WCHAR Units[63]; };
struct SpikeCreateIn { ULONG Kind; SpikeName Key; SpikeName Name; };
struct SpikeEndpointIo { ULONG Endpoint; };
struct SpikeMapOut { ULONGLONG Address; ULONGLONG Length; };
struct SpikeStatusOut { ULONG Running; ULONG Removed; ULONGLONG PacketsCompleted; ULONGLONG StreamsOpened; };
#pragma pack(pop)

static HANDLE g_control = INVALID_HANDLE_VALUE;
static unsigned char* g_block = nullptr;   // the last mapped endpoint block
static bool g_counter = false;             // play a frame counter instead of a sine

#pragma pack(push, 8)
struct SpikeControl { volatile LONG64 RunStartQpc; volatile LONG64 QpcFrequency; volatile LONG Running; volatile ULONG BufferBytes; volatile LONG64 PositionAsks; };
#pragma pack(pop)
const int kBufferFrames = 2560;
const int kPage = 4096;

static LONG64 Qpc() { LARGE_INTEGER q; QueryPerformanceCounter(&q); return q.QuadPart; }

// Frames since the stream started, by the same clock the driver reports.
static double FramesNow(const SpikeControl* c) { return (double)(Qpc() - c->RunStartQpc) * 48000.0 / (double)c->QpcFrequency; }

static bool WaitRunning(const SpikeControl* c, int ms)
{
    ULONGLONG end = GetTickCount64() + ms;
    while (!c->Running && GetTickCount64() < end) Sleep(1);
    return c->Running != 0;
}

// Render side: watches the cyclic buffer for what the audio engine writes and
// says how far ahead of the reported position it writes.
static void Watch(int ms)
{
    if (!g_block) { printf("map an endpoint first\n"); return; }
    auto* c = (SpikeControl*)g_block;
    auto* ring = (volatile int*)(g_block + kPage);
    if (!WaitRunning(c, 15000)) { printf("no stream started\n"); return; }
    static int prev[kBufferFrames], cur[kBufferFrames];
    for (int i = 0; i < kBufferFrames; i++) prev[i] = ring[i * 2];
    double minAfter = 1e9, maxAfter = -1e9, minBefore = 1e9, minStart = 1e9, lastEnd = -1, lastEndAbs = 0;
    int writes = 0, shown = 0;
    double sumLen = 0;
    ULONGLONG end = GetTickCount64() + ms;
    while (GetTickCount64() < end && c->Running) {
        double now = FramesNow(c);
        for (int i = 0; i < kBufferFrames; i++) cur[i] = ring[i * 2];
        int first = -1, count = 0;
        for (int i = 0; i < kBufferFrames; i++) if (cur[i] != prev[i]) { count++; }
        if (count > 0) {
            for (int i = 0; i < kBufferFrames; i++) {
                int before = (i + kBufferFrames - 1) % kBufferFrames;
                if (cur[i] != prev[i] && cur[before] == prev[before]) { first = i; break; }
            }
            if (first < 0) first = 0;
            int endSlot = (first + count) % kBufferFrames;
            // How far the write's end and start are ahead of the position, in ring order.
            double posSlot = fmod(now, (double)kBufferFrames);
            double after = fmod(endSlot - posSlot + 2.0 * kBufferFrames, (double)kBufferFrames);
            double startAhead = fmod(first - posSlot + 2.0 * kBufferFrames, (double)kBufferFrames);
            double base = now + after;
            if (lastEnd >= 0) { double before = lastEndAbs - now; if (before < minBefore) minBefore = before; }
            if (after < minAfter) minAfter = after;
            if (after > maxAfter) maxAfter = after;
            if (startAhead < minStart) minStart = startAhead;
            lastEnd = endSlot; lastEndAbs = base; writes++; sumLen += count;
            if (shown < 8) { printf("  write %d: slots %d..%d (%d frames), position %.1f, ends %.1f frames ahead, sample %d\n", writes, first, endSlot, count, now, after, cur[(endSlot + kBufferFrames - 1) % kBufferFrames] >> 8); shown++; }
            memcpy(prev, cur, sizeof(prev));
        }
        Sleep(0);
    }
    printf("render: %d writes, mean %.0f frames; end of a write is %.1f to %.1f frames ahead of the position; a write starts at least %.1f frames ahead; when the next write is seen the newest data is still %.1f frames ahead at worst; position asked %lld times\n",
        writes, writes ? sumLen / writes : 0, minAfter, maxAfter, minStart, minBefore, c->PositionAsks);
}

// Capture side: writes a frame counter into the cyclic buffer one period at a
// time, each period `delayUs` after its last frame is due, as an engine would.
static void Feed(int ms, int delayUs)
{
    if (!g_block) { printf("map an endpoint first\n"); return; }
    auto* c = (SpikeControl*)g_block;
    auto* ring = (volatile int*)(g_block + kPage);
    if (!WaitRunning(c, 15000)) { printf("no stream started\n"); return; }
    ULONGLONG end = GetTickCount64() + ms;
    long long period = (long long)(FramesNow(c) / 480) + 1;
    long long written = 0;
    double worstLate = 0;
    SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
    while (GetTickCount64() < end && c->Running) {
        double due = (double)(period + 1) * 480 + delayUs * 0.048;
        while (FramesNow(c) < due) YieldProcessor();   // spin: Sleep is far too coarse here
        double late = FramesNow(c) - due;
        if (late > worstLate) worstLate = late;
        for (int i = 0; i < 480; i++) {
            long long n = period * 480 + i;
            int v = (int)(0.25 * 2147483647.0 * sin(2.0 * 3.14159265358979 * 1000.0 * (double)(n % 48000) / 48000.0));
            ring[(n % kBufferFrames) * 2] = v;
            ring[(n % kBufferFrames) * 2 + 1] = v;
        }
        period++; written++;
    }
    printf("capture feed: %lld periods written, each %d us after its end; the writer was at worst %.1f frames late\n", written, delayUs, worstLate);
}


static std::wstring ControlPath()
{
    return L"\\\\.\\cachyqvad";
}

static HANDLE OpenControl()
{
    std::wstring path = ControlPath();
    if (path.empty()) { printf("no control interface present\n"); return INVALID_HANDLE_VALUE; }
    HANDLE h = CreateFileW(path.c_str(), GENERIC_READ | GENERIC_WRITE, 0, nullptr, OPEN_EXISTING, 0, nullptr);
    if (h == INVALID_HANDLE_VALUE) printf("open failed: error %lu (%ls)\n", GetLastError(), path.c_str());
    else printf("opened %ls\n", path.c_str());
    return h;
}

static bool Io(DWORD code, void* in, DWORD inLen, void* out, DWORD outLen, DWORD* got = nullptr)
{
    DWORD n = 0;
    BOOL ok = DeviceIoControl(g_control, code, in, inLen, out, outLen, &n, nullptr);
    if (got) *got = n;
    if (!ok) printf("request %08lx failed: error %lu\n", code, GetLastError());
    return ok != 0;
}

static void SetName(SpikeName& to, const char* from)
{
    int n = MultiByteToWideChar(CP_UTF8, 0, from, -1, to.Units, 63);
    to.Len = (USHORT)(n > 0 ? n - 1 : 0);
}

static void DrainLog()
{
    static char buffer[16384];
    DWORD got = 0;
    if (Io(IOCTL_SPIKE_LOG, nullptr, 0, buffer, sizeof(buffer), &got)) {
        printf("--- driver log (%lu bytes)\n%.*s--- end\n", got, (int)got, buffer);
    }
}

static const char* StateName(DWORD s)
{
    switch (s) {
    case DEVICE_STATE_ACTIVE: return "active";
    case DEVICE_STATE_DISABLED: return "disabled";
    case DEVICE_STATE_NOTPRESENT: return "notpresent";
    case DEVICE_STATE_UNPLUGGED: return "unplugged";
    default: return "?";
    }
}

static IMMDevice* FindOrList(const wchar_t* match, bool list)
{
    IMMDeviceEnumerator* enumerator = nullptr;
    IMMDevice* found = nullptr;
    if (FAILED(CoCreateInstance(__uuidof(MMDeviceEnumerator), nullptr, CLSCTX_ALL, __uuidof(IMMDeviceEnumerator), (void**)&enumerator))) {
        printf("no device enumerator\n");
        return nullptr;
    }
    for (int flow = 0; flow < 2; flow++) {
        IMMDeviceCollection* all = nullptr;
        if (FAILED(enumerator->EnumAudioEndpoints((EDataFlow)flow, list ? DEVICE_STATEMASK_ALL : DEVICE_STATE_ACTIVE, &all))) continue;
        UINT count = 0;
        all->GetCount(&count);
        for (UINT i = 0; i < count; i++) {
            IMMDevice* device = nullptr;
            if (FAILED(all->Item(i, &device))) continue;
            LPWSTR id = nullptr;
            DWORD state = 0;
            device->GetId(&id);
            device->GetState(&state);
            IPropertyStore* store = nullptr;
            PROPVARIANT name; PropVariantInit(&name);
            PROPVARIANT iface; PropVariantInit(&iface);
            if (SUCCEEDED(device->OpenPropertyStore(STGM_READ, &store))) {
                store->GetValue(PKEY_Device_FriendlyName, &name);
                store->GetValue(PKEY_DeviceInterface_FriendlyName, &iface);
                store->Release();
            }
            const wchar_t* n = name.vt == VT_LPWSTR ? name.pwszVal : L"";
            if (list) {
                printf("%s %-10s %ls | %ls | %ls\n", flow == 0 ? "render " : "capture", StateName(state), id, n,
                    iface.vt == VT_LPWSTR ? iface.pwszVal : L"");
            } else if (found == nullptr && wcsstr(n, match) != nullptr) {
                found = device;
                device = nullptr;
                printf("found %ls | %ls\n", id, n);
            }
            PropVariantClear(&name);
            PropVariantClear(&iface);
            CoTaskMemFree(id);
            if (device) device->Release();
        }
        all->Release();
    }
    enumerator->Release();
    return found;
}

static void Stream(const char* nameUtf8, int ms, bool render)
{
    wchar_t match[128];
    MultiByteToWideChar(CP_UTF8, 0, nameUtf8, -1, match, 128);
    IMMDevice* device = FindOrList(match, false);
    if (!device) { printf("no active endpoint named like %s\n", nameUtf8); return; }
    IAudioClient* client = nullptr;
    HRESULT hr = device->Activate(__uuidof(IAudioClient), CLSCTX_ALL, nullptr, (void**)&client);
    if (FAILED(hr)) { printf("Activate failed %08lx\n", hr); device->Release(); return; }
    WAVEFORMATEX* mix = nullptr;
    client->GetMixFormat(&mix);
    auto* ext = (WAVEFORMATEXTENSIBLE*)mix;
    printf("mix format: tag %04x rate %lu ch %u bits %u sub %08lx\n", mix->wFormatTag, mix->nSamplesPerSec, mix->nChannels,
        mix->wBitsPerSample, mix->wFormatTag == WAVE_FORMAT_EXTENSIBLE ? ext->SubFormat.Data1 : 0);
    REFERENCE_TIME defPeriod = 0, minPeriod = 0;
    client->GetDevicePeriod(&defPeriod, &minPeriod);
    printf("device period: default %lld, minimum %lld (100 ns units)\n", defPeriod, minPeriod);
    HANDLE event = CreateEventW(nullptr, FALSE, FALSE, nullptr);
    hr = client->Initialize(AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_EVENTCALLBACK, 0, 0, mix, nullptr);
    if (FAILED(hr)) { printf("Initialize failed %08lx\n", hr); return; }
    client->SetEventHandle(event);
    UINT32 frames = 0;
    client->GetBufferSize(&frames);
    printf("buffer %u frames\n", frames);
    IAudioRenderClient* out = nullptr;
    IAudioCaptureClient* in = nullptr;
    if (render) client->GetService(__uuidof(IAudioRenderClient), (void**)&out);
    else client->GetService(__uuidof(IAudioCaptureClient), (void**)&in);
    hr = client->Start();
    if (FAILED(hr)) { printf("Start failed %08lx\n", hr); return; }
    double phase = 0;
    long long counter = 1, breaks = 0, zeros = 0, good = 0, badFrames = 0, seen = 0;
    double x1 = 0, x2 = 0, level = 0; bool inBreak = false; int shownBreaks = 0;
    const double k2 = 2.0 * cos(2.0 * 3.14159265358979 * 1000.0 / 48000.0);
    ULONGLONG end = GetTickCount64() + ms;
    ULONGLONG total = 0;
    double peak = 0;
    HRESULT last = S_OK;
    while (GetTickCount64() < end) {
        if (WaitForSingleObject(event, 500) != WAIT_OBJECT_0) { printf("no stream event for 500 ms\n"); continue; }
        if (render) {
            UINT32 padding = 0;
            last = client->GetCurrentPadding(&padding);
            if (FAILED(last)) break;
            UINT32 room = frames - padding;
            BYTE* data = nullptr;
            last = out->GetBuffer(room, &data);
            if (FAILED(last)) break;
            float* f = (float*)data;
            for (UINT32 i = 0; i < room; i++) {
                float s = g_counter ? (float)(counter++ & 0x7FFFFF) / 8388608.0f : (float)(0.5 * sin(phase));
                phase += 2.0 * 3.14159265358979 * 1000.0 / mix->nSamplesPerSec;
                for (WORD c = 0; c < mix->nChannels; c++) f[i * mix->nChannels + c] = s;
            }
            out->ReleaseBuffer(room, 0);
            total += room;
        } else {
            for (;;) {
                BYTE* data = nullptr; UINT32 got = 0; DWORD flags = 0;
                last = in->GetBuffer(&data, &got, &flags, nullptr, nullptr);
                if (last != S_OK) break;
                float* f = (float*)data;
                for (UINT32 i = 0; i < got * mix->nChannels; i++) if (fabs(f[i]) > peak) peak = fabs(f[i]);
                // The feed is a 1 kHz sine, so x[i+1] = 2cos(w)x[i] - x[i-1] holds
                // through any gain or filter. Where it fails, the tone's phase jumped.
                for (UINT32 i = 0; i < got; i++) {
                    double v = f[i * mix->nChannels];
                    double amp = fabs(v) > fabs(x1) ? fabs(v) : fabs(x1);
                    if (amp > level) level = amp; else level *= 0.9999;
                    if (seen >= 48000 && level > 1e-6) {   // skip the first second: Windows' own start-up ramp
                        double r = v - k2 * x1 + x2;
                        bool bad = fabs(r) > 0.05 * level;
                        if (bad && !inBreak) { breaks++; if (shownBreaks++ < 6) printf("  phase jump at recorded frame %llu\n", total + i); }
                        if (bad) badFrames++; else good++;
                        inBreak = bad;
                    }
                    if (v == 0.0) zeros++;
                    x2 = x1; x1 = v; seen++;
                }
                total += got;
                in->ReleaseBuffer(got);
            }
            if (FAILED(last)) break;
        }
    }
    printf("%s %llu frames in %d ms, last result %08lx, capture peak %.4f\n", render ? "played" : "recorded", total, ms, last, peak);
    if (!render) printf("capture check: %lld frames in phase, %lld phase jumps (%lld frames), %lld zero frames, level %.4f\n", good, breaks, badFrames, zeros, level);
    client->Stop();
    if (out) out->Release();
    if (in) in->Release();
    client->Release();
    device->Release();
    CoTaskMemFree(mix);
}

template <typename T> static bool KsGet(HANDLE h, const GUID& set, ULONG id, ULONG pin, T* out, DWORD outLen = sizeof(T), DWORD* got = nullptr)
{
    KSP_PIN p = {};
    p.Property.Set = set; p.Property.Id = id; p.Property.Flags = KSPROPERTY_TYPE_GET; p.PinId = pin;
    DWORD n = 0;
    DWORD inLen = (set == KSPROPSETID_Pin) ? sizeof(KSP_PIN) : sizeof(KSPROPERTY);
    BOOL ok = DeviceIoControl(h, IOCTL_KS_PROPERTY, &p, inLen, out, outLen, &n, nullptr);
    if (got) *got = n;
    if (!ok) printf("    (set %08lx id %lu pin %lu: error %lu)\n", set.Data1, id, pin, GetLastError());
    return ok != 0;
}

// Prints what the driver's audio filters tell a KS client: pins and connections.
static void DumpKs()
{
    HDEVINFO set = SetupDiGetClassDevsW(&KSCATEGORY_AUDIO, nullptr, nullptr, DIGCF_PRESENT | DIGCF_DEVICEINTERFACE);
    SP_DEVICE_INTERFACE_DATA data = { sizeof(data) };
    for (DWORD i = 0; SetupDiEnumDeviceInterfaces(set, nullptr, &KSCATEGORY_AUDIO, i, &data); i++) {
        DWORD need = 0;
        SetupDiGetDeviceInterfaceDetailW(set, &data, nullptr, 0, &need, nullptr);
        auto* detail = (SP_DEVICE_INTERFACE_DETAIL_DATA_W*)calloc(1, need);
        detail->cbSize = sizeof(*detail);
        SetupDiGetDeviceInterfaceDetailW(set, &data, detail, need, nullptr, nullptr);
        std::wstring path = detail->DevicePath;
        free(detail);
        if (path.find(L"cachyqvad") == std::wstring::npos) continue;
        printf("filter %ls\n", path.c_str());
        HANDLE h = CreateFileW(path.c_str(), GENERIC_READ | GENERIC_WRITE, 0, nullptr, OPEN_EXISTING, 0, nullptr);
        if (h == INVALID_HANDLE_VALUE) { printf("  open failed: error %lu\n", GetLastError()); continue; }
        ULONG pins = 0;
        KsGet(h, KSPROPSETID_Pin, KSPROPERTY_PIN_CTYPES, 0, &pins);
        printf("  %lu pins\n", pins);
        for (ULONG p = 0; p < pins && p < 8; p++) {
            KSPIN_DATAFLOW flow = (KSPIN_DATAFLOW)0; KSPIN_COMMUNICATION comm = (KSPIN_COMMUNICATION)99; GUID cat = {}; KSPIN_CINSTANCES inst = {};
            KsGet(h, KSPROPSETID_Pin, KSPROPERTY_PIN_DATAFLOW, p, &flow);
            KsGet(h, KSPROPSETID_Pin, KSPROPERTY_PIN_COMMUNICATION, p, &comm);
            KsGet(h, KSPROPSETID_Pin, KSPROPERTY_PIN_CATEGORY, p, &cat);
            KsGet(h, KSPROPSETID_Pin, KSPROPERTY_PIN_CINSTANCES, p, &inst);
            printf("  pin %lu: dataflow %d (1=in 2=out) communication %d (0=none 1=sink 2=source 3=both 4=bridge) category %08lx-%04x instances %lu/%lu\n",
                p, (int)flow, (int)comm, cat.Data1, cat.Data2, inst.CurrentCount, inst.PossibleCount);
            BYTE ranges[2048]; DWORD got = 0;
            if (KsGet(h, KSPROPSETID_Pin, KSPROPERTY_PIN_DATARANGES, p, ranges, sizeof(ranges), &got)) {
                auto* multi = (KSMULTIPLE_ITEM*)ranges;
                auto* r = (KSDATARANGE_AUDIO*)(multi + 1);
                printf("    %lu data ranges", multi->Count);
                if (multi->Count > 0 && r->DataRange.FormatSize >= sizeof(KSDATARANGE_AUDIO))
                    printf("; first: sub %08lx ch<=%lu bits %lu-%lu rate %lu-%lu", r->DataRange.SubFormat.Data1, r->MaximumChannels,
                        r->MinimumBitsPerSample, r->MaximumBitsPerSample, r->MinimumSampleFrequency, r->MaximumSampleFrequency);
                printf("\n");
            }
        }
        BYTE conns[1024]; DWORD got = 0;
        if (KsGet(h, KSPROPSETID_Topology, KSPROPERTY_TOPOLOGY_CONNECTIONS, 0, conns, sizeof(conns), &got)) {
            auto* multi = (KSMULTIPLE_ITEM*)conns;
            auto* c = (KSTOPOLOGY_CONNECTION*)(multi + 1);
            printf("  %lu connections\n", multi->Count);
            for (ULONG k = 0; k < multi->Count; k++)
                printf("    node %ld pin %lu -> node %ld pin %lu\n", (long)c[k].FromNode, c[k].FromNodePin, (long)c[k].ToNode, c[k].ToNodePin);
        }
        if (KsGet(h, KSPROPSETID_Topology, KSPROPERTY_TOPOLOGY_NODES, 0, conns, sizeof(conns), &got))
            printf("  %lu nodes\n", ((KSMULTIPLE_ITEM*)conns)->Count);
        CloseHandle(h);
    }
    SetupDiDestroyDeviceInfoList(set);
}

int main(int argc, char** argv)
{
    setvbuf(stdout, nullptr, _IONBF, 0);
    CoInitializeEx(nullptr, COINIT_MULTITHREADED);
    for (int i = 1; i < argc; i++) {
        std::string step = argv[i];
        if (step == "open") {
            g_control = OpenControl();
        } else if (step == "open2") {
            HANDLE second = OpenControl();
            if (second != INVALID_HANDLE_VALUE) { printf("SECOND OPEN SUCCEEDED\n"); CloseHandle(second); }
        } else if (step == "create" && i + 3 < argc) {
            SpikeCreateIn in = {};
            SpikeEndpointIo out = {};
            in.Kind = argv[i + 1][0] == 'r' ? 1 : 2;
            SetName(in.Key, argv[i + 2]);
            SetName(in.Name, argv[i + 3]);
            LARGE_INTEGER a, b, f;
            QueryPerformanceFrequency(&f);
            QueryPerformanceCounter(&a);
            bool ok = Io(IOCTL_SPIKE_CREATE, &in, sizeof(in), &out, sizeof(out));
            QueryPerformanceCounter(&b);
            if (ok) printf("created endpoint %lu (%s) in %.1f ms\n", out.Endpoint, argv[i + 2], (b.QuadPart - a.QuadPart) * 1000.0 / f.QuadPart);
            i += 3;
        } else if (step == "map" && i + 1 < argc) {
            SpikeEndpointIo in = { (ULONG)atoi(argv[++i]) };
            SpikeMapOut out = {};
            if (Io(IOCTL_SPIKE_MAP, &in, sizeof(in), &out, sizeof(out))) {
                g_block = (unsigned char*)(ULONG_PTR)out.Address;
                printf("mapped endpoint %lu at %p, %llu bytes\n", in.Endpoint, (void*)g_block, out.Length);
            }
        } else if (step == "remove" && i + 1 < argc) {
            SpikeEndpointIo in = { (ULONG)atoi(argv[++i]) };
            if (Io(IOCTL_SPIKE_REMOVE, &in, sizeof(in), nullptr, 0)) printf("removal of endpoint %lu started\n", in.Endpoint);
        } else if (step == "status" && i + 1 < argc) {
            SpikeEndpointIo in = { (ULONG)atoi(argv[++i]) };
            SpikeStatusOut out = {};
            if (Io(IOCTL_SPIKE_STATUS, &in, sizeof(in), &out, sizeof(out)))
                printf("endpoint %lu: running %lu removed %lu packets %llu streams %llu\n", in.Endpoint, out.Running, out.Removed, out.PacketsCompleted, out.StreamsOpened);
        } else if (step == "log") {
            HANDLE keep = g_control;
            std::wstring path = ControlPath() + L"\\log";
            g_control = CreateFileW(path.c_str(), GENERIC_READ, FILE_SHARE_READ | FILE_SHARE_WRITE, nullptr, OPEN_EXISTING, 0, nullptr);
            if (g_control == INVALID_HANDLE_VALUE) printf("log open failed: error %lu\n", GetLastError());
            else { DrainLog(); CloseHandle(g_control); }
            g_control = keep;
        } else if (step == "ks") {
            DumpKs();
        } else if (step == "list") {
            FindOrList(L"", true);
        } else if ((step == "play" || step == "rec") && i + 2 < argc) {
            Stream(argv[i + 1], atoi(argv[i + 2]), step == "play");
            i += 2;
        } else if (step == "waitactive" && i + 2 < argc) {
            wchar_t match[128];
            MultiByteToWideChar(CP_UTF8, 0, argv[i + 1], -1, match, 128);
            ULONGLONG start = GetTickCount64(), limit = start + atoi(argv[i + 2]);
            IMMDevice* d = nullptr;
            while (!(d = FindOrList(match, false)) && GetTickCount64() < limit) Sleep(10);
            printf("%s after %llu ms\n", d ? "active" : "NOT active", GetTickCount64() - start);
            if (d) d->Release();
            i += 2;
        } else if (step == "watch" && i + 1 < argc) {
            Watch(atoi(argv[++i]));
        } else if (step == "feed" && i + 2 < argc) {
            Feed(atoi(argv[i + 1]), atoi(argv[i + 2]));
            i += 2;
        } else if (step == "playc" && i + 2 < argc) {
            g_counter = true;
            Stream(argv[i + 1], atoi(argv[i + 2]), true);
            g_counter = false;
            i += 2;
        } else if (step == "wait" && i + 1 < argc) {
            Sleep(atoi(argv[++i]));
        } else if (step == "hang") {
            printf("hanging, pid %lu\n", GetCurrentProcessId());
            Sleep(INFINITE);
        } else {
            printf("unknown step %s\n", step.c_str());
            return 2;
        }
    }
    return 0;
}
