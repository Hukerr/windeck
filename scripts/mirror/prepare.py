# SPDX-License-Identifier: GPL-3.0-or-later
"""Prepare a separate Windows UxPlay 1.74 source tree for WinDeck's video-only viewer.

Base: FDH2/UxPlay 026f9ba0a59d41002958e32f594c50d4be12c687. The receiver
remains a separate GPL program. This script changes its display sink and
status output and Windows network adapter selection. AirPlay authentication
stays upstream.
"""
from pathlib import Path
import sys

root = Path(sys.argv[1])


def patch(relative, changes):
    path = root / relative
    source = path.read_text(encoding='utf-8')
    for before, after in changes:
        if source.count(before) != 1:
            raise ValueError(f'Unexpected source in {relative}: {before}')
        source = source.replace(before, after)
    path.write_text(source, encoding='utf-8', newline='\n')


# Windows may enumerate a VPN first, including one with a default gateway.
# Use a physical LAN for discovery in preference to a virtual Ethernet NIC.
# Do not change any system routes or fall back to sending via INADDR_ANY.
mdns = 'lib/mdnsd/mdnsd.c'
source = (root / mdns).read_text(encoding='utf-8')
start = source.index('    if (dwRetVal == NO_ERROR) {', source.index('static uint32_t mdns_get_default_ipv4(void)'))
end = source.index('    free(pAddresses);\n#else', start)
patch(mdns, [
    (source[start:end], '''    if (dwRetVal == NO_ERROR) {
        int best = 0;
        for (IP_ADAPTER_ADDRESSES *nic = pAddresses; nic; nic = nic->Next) {
            if (nic->OperStatus != IfOperStatusUp || (nic->Flags & IP_ADAPTER_NO_MULTICAST) ||
                (nic->IfType != IF_TYPE_ETHERNET_CSMACD && nic->IfType != IF_TYPE_IEEE80211)) continue;
            MIB_IF_ROW2 row = {0};
            row.InterfaceIndex = nic->IfIndex;
            int hw = GetIfEntry2(&row) == NO_ERROR && row.InterfaceAndOperStatusFlags.HardwareInterface;
            int rank = 2 * hw + (nic->FirstGatewayAddress != NULL);
            if (rank <= best) continue;
            for (IP_ADAPTER_UNICAST_ADDRESS *u = nic->FirstUnicastAddress; u; u = u->Next) {
                if (!u->Address.lpSockaddr || u->Address.lpSockaddr->sa_family != AF_INET ||
                    u->DadState != IpDadStatePreferred) continue;
                uint32_t ip = ((struct sockaddr_in *)u->Address.lpSockaddr)->sin_addr.s_addr;
                if (!ip || (ntohl(ip) >> 24) == 127 || (ntohl(ip) >> 16) == 0xa9fe) continue;
                addr = ip;
                best = rank;
                break;
            }
        }
    }
'''),
    ('static int mdns_open_socket4(uint32_t iface_addr)\n{', '''static int mdns_open_socket4(uint32_t iface_addr)
{
    if (!iface_addr) return -1;'''),
    ('        setsockopt(fd, IPPROTO_IP, IP_MULTICAST_IF, (const char *) &iface, sizeof(iface));', '''        if (setsockopt(fd, IPPROTO_IP, IP_MULTICAST_IF, (const char *) &iface, sizeof(iface))) {
            CLOSESOCKET(fd);
            return -1;
        }'''),
    ('''        if (iface_addr) {
            mreq.imr_interface.s_addr = htonl(INADDR_ANY);
            if (setsockopt(fd, IPPROTO_IP, IP_ADD_MEMBERSHIP,
                           (const char *) &mreq, sizeof(mreq)) == 0) {
                return fd;
            }
        }
''', ''),
])

# STDOUT is a private inherited pipe. Keep all third party logging off it.
# One tag byte, a little-endian u32 payload length, then the packet body.
output = r'''
#include <fcntl.h>
#include <io.h>
#include <mutex>
static FILE *viewer;
extern "C" void viewer_send(char kind, const void *bytes, unsigned int len) {
    static std::mutex lock;
    std::lock_guard<std::mutex> guard(lock);
    if (fputc(kind, viewer) == EOF || fwrite(&len, 4, 1, viewer) != 1 ||
        (len && fwrite(bytes, 1, len, viewer) != len) || fflush(viewer)) _exit(1);
}
'''
patch('uxplay.cpp', [
    ('#define VERSION "1.74"', '#define VERSION "1.74"\n' + output),
    ('    std::vector<char> server_hw_addr;', '''    int channel = _dup(_fileno(stdout));
    if (channel < 0 || _setmode(channel, _O_BINARY) < 0 ||
        !(viewer = _fdopen(channel, "wb")) || _dup2(_fileno(stderr), _fileno(stdout))) return 2;
    std::vector<char> server_hw_addr;'''),
    ('void display_pin(void *cls, char *pin) {', '''void display_pin(void *cls, char *pin) {
    viewer_send('P', pin, (unsigned int) strlen(pin));
    return;'''),
    ('    reconnect:\n    compression_type', '''    viewer_send('R', nullptr, 0);
    reconnect:
    compression_type'''),
    ('    open_connections--;', '''    open_connections--;
    if (open_connections == 0) viewer_send('D', nullptr, 0);'''),
    ('    geom.width_source = (int) width_source;', '''    unsigned short rect[] = {width_source, height_source, x_offset, y_offset, width, height};
    viewer_send('G', rect, sizeof(rect));
    geom.width_source = (int) width_source;'''),
    ('    if (start_dnssd(server_hw_addr, server_name)) {', '''    // The standalone preflight runs the real renderer without advertising on the LAN.
    if (getenv("WINDECK_RECEIVER_CHECK")) {
        viewer_send('T', nullptr, 0);
        // Optional local decoder check. Input is a single Annex B IDR access unit.
        // WinDeck launches this program with a null stdin and a clean environment.
        _setmode(_fileno(stdin), _O_BINARY);
        std::vector<unsigned char> sample(1 << 20);
        int size = (int) fread(sample.data(), 1, sample.size(), stdin);
        if (size > 0) {
            if (size == (int) sample.size() || video_set_codec_and_size(nullptr, VIDEO_CODEC_H264,
                    360, 640, 0, 0, 360, 640)) return 3;
            int count = 1;
            for (uint64_t frame=0; frame<15; frame++) {
                uint64_t pts = frame * 33333333;
                video_renderer_render_buffer(sample.data(), &size, &count, &pts);
                g_usleep(33333);
            }
            g_usleep(200000);
        }
        return 0;
    }
    if (start_dnssd(server_hw_addr, server_name)) {'''),
])

# Stop this disposable session if a random code cannot be obtained.
patch('lib/raop_handlers.h', [
    ('pin_4 = 1234;', 'exit(2);'),
    ('logger_log(raop->logger, LOGGER_ERR, "Failed to allocate raop->random_pw");', 'exit(2);'),
])

sink = r'''
#include <gst/app/gstappsink.h>
extern void viewer_send(char, const void *, unsigned int);
static GstFlowReturn deliver_sample(GstAppSink *sink, gpointer context) {
    GstSample *sample = gst_app_sink_pull_sample(sink);
    if (!sample) return GST_FLOW_EOS;
    GstBuffer *buffer = gst_sample_get_buffer(sample);
    GstMapInfo info;
    if (buffer && gst_buffer_map(buffer, &info, GST_MAP_READ)) {
        if (info.size <= 4194304) viewer_send('J', info.data, (unsigned int) info.size);
        gst_buffer_unmap(buffer, &info);
    }
    gst_sample_unref(sample);
    return GST_FLOW_OK;
}
'''
patch('renderers/video_renderer.c', [
    ('#include <gst/app/gstappsrc.h>', '#include <gst/app/gstappsrc.h>\n' + sink),
    # The WebView decodes the direct path. Do not wait for the unused
    # GStreamer decoder to preroll, including after a phone rotation.
    ('    renderer = renderer_used;', '''    if (!video_is_jpeg && !video_is_h265 && getenv("WINDECK_H264")) return 0;
    renderer = renderer_used;'''),
    # One AirPlay access unit is one Annex B packet. Preserve parameter sets,
    # slices and all inter-frame dependencies. Only the compatibility mode
    # decodes and re-encodes each frame in the receiver.
    ('    g_assert(data_len != 0);', '''    g_assert(data_len != 0);
    if (getenv("WINDECK_H264")) {
        if (!data || *data_len < 4 || *data_len > 4194304 || data[0]) {
            viewer_send('X', NULL, 0);
        } else {
            viewer_send('H', data, (unsigned int)*data_len);
        }
        return 0;
    }'''),
    ('                g_string_append(launch, videosink);\n                g_string_append(launch, " name=");', '''                if (!strcmp(videosink, "appsink"))
                    g_string_append(launch, "video/x-raw,format=I420 ! queue max-size-buffers=1 leaky=downstream ! jpegenc quality=85 ! ");
                g_string_append(launch, videosink);
                g_string_append(launch, " name=");'''),
    ('            g_assert (renderer_type[i]->pipeline);\n            GstClock *clock', '''            g_assert (renderer_type[i]->pipeline);
            if (!strcmp(videosink, "appsink")) {
                GstElement *out = gst_bin_get_by_name(GST_BIN(renderer_type[i]->pipeline), "appsink_h264");
                if (!out) exit(2);
                GstAppSinkCallbacks callbacks = {0};
                callbacks.new_sample = deliver_sample;
                gst_app_sink_set_callbacks(GST_APP_SINK(out), &callbacks, NULL, NULL);
                gst_object_unref(out);
            }
            GstClock *clock'''),
])
# This build never renders audio. Require the actual video plugins instead of libav.
patch('renderers/audio_renderer.c', [
    ('"app", "libav", "playback", "autodetect", "videoparsersbad"',
     '"app", "jpeg", "openh264", "videoconvertscale", "videoparsersbad"'),
    ('"plugins-base", "libav", "plugins-base", "plugins-good", "plugins-bad"',
     '"plugins-base", "plugins-good", "plugins-bad", "plugins-base", "plugins-bad"'),
])
