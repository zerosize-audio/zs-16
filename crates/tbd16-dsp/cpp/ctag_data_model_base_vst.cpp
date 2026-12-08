/***************
CTAG TBD >>to be determined<< is an open source eurorack synthesizer module.

A project conceived within the Creative Technologies Arbeitsgruppe of
Kiel University of Applied Sciences: https://www.creative-technologies.de

(c) 2020-2026 by Robert Manzke. All rights reserved.

The CTAG TBD software is licensed under the GNU General Public License
(GPL 3.0), available here: https://www.gnu.org/licenses/gpl-3.0.txt

CTAG TBD is provided "as is" without any express or implied warranties.
***************/

// Replacement for the upstream ctagDataModelBase.cpp used by the desktop VST3/CLAP builds.
// Differences from upstream:
//   * storeJSON writes a temporary file next to the target and renames it into place, so a
//     reader never sees a half-written file. Every plugin load rewrites the plugin's
//     user/plugins/mp-<id>.json; on the desktop several instances and processes (DAWs with
//     several instances, hosts that sandbox each plugin, parallel test runs) share that folder,
//     and with upstream's truncate-and-write they could tear the file;
//   * a user/ copy that no longer parses is replaced by its factory/ counterpart (upstream only
//     recovers files under data/), so a damaged user patch cannot silence a plugin for good.

#include "esp_log.h"
#include "esp_heap_caps.h"
#include "rapidjson/filewritestream.h"
#include "rapidjson/stringbuffer.h"
#include "rapidjson/writer.h"
#include "rapidjson/filereadstream.h"
#include <atomic>
#include <chrono>
#include <cstdio>
#include <filesystem>
#include <regex>
#include <string>
#include <system_error>
#include "ctagDataModelBase.hpp"

#ifdef _WIN32
#include <process.h>
#define CTAG_GETPID _getpid
#else
#include <unistd.h>
#define CTAG_GETPID getpid
#endif

#define MB_BUF_SZ 4096

namespace {

/// Parses `fn` into `d` using `buffer` (MB_BUF_SZ bytes). False if it cannot be opened or parsed.
bool parse_file(Document &d, const string &fn, char *buffer) {
    d.GetAllocator().Clear();
    FILE *f = fopen(fn.c_str(), "rb");
    if (f == nullptr) return false;
    FileReadStream is(f, buffer, MB_BUF_SZ);
    d.ParseStream(is);
    fclose(f);
    return !d.HasParseError();
}

/// The factory/ counterpart of a file under user/, or "" when `fn` is not under user/.
string factory_counterpart(const string &fn) {
    for (const char *sep : {"/user/", "\\user\\"}) {
        const auto pos = fn.rfind(sep);
        if (pos != string::npos) {
            string out = fn;
            out.replace(pos + 1, 4, "factory");
            return out;
        }
    }
    return "";
}

} // namespace

void CTAG::SP::ctagDataModelBase::loadJSON(Document &d, const string &fn) {
    d.GetAllocator().Clear();
    fp = fopen(fn.c_str(), "rb");
    if (fp == NULL) {
        ESP_LOGE("JSON", "could not open file %s", fn.c_str());
        return;
    }
    FileReadStream is(fp, buffer, MB_BUF_SZ);
    d.ParseStream(is);
    fclose(fp);
    fp = nullptr;
    if (!d.HasParseError()) return;

    ESP_LOGE("JSON", "File %s has a parse error!", fn.c_str());

    // A damaged user copy: start again from the factory file and repair the user copy
    const string factory = factory_counterpart(fn);
    if (!factory.empty()) {
        if (parse_file(d, factory, buffer)) {
            ESP_LOGE("JSON", "Replaced it with %s", factory.c_str());
            storeJSON(d, fn);
            return;
        }
    }

    // Upstream recovery: files under data/ have a backup under dbup/
    const string backup_file_name = std::regex_replace(fn, std::regex("data"), "dbup");
    ESP_LOGE("JSON", "Trying to replace with backup file %s", backup_file_name.c_str());
    if (parse_file(d, backup_file_name, buffer)) {
        storeJSON(d, fn);
    } else {
        ESP_LOGE("JSON", "FATAL ERROR: Could not recover from backup file %s",
                 backup_file_name.c_str());
    }
}

void CTAG::SP::ctagDataModelBase::storeJSON(Document &d, const string &fn) {
    static std::atomic<unsigned> counter{0};
    StringBuffer out;
    Writer<StringBuffer> writer(out);
    d.Accept(writer);

    const auto stamp = std::chrono::steady_clock::now().time_since_epoch().count();
    const string tmp = fn + ".tmp-" + std::to_string(CTAG_GETPID()) + "-" +
                       std::to_string(counter.fetch_add(1)) + "-" + std::to_string(stamp);
    FILE *f = fopen(tmp.c_str(), "wb");
    if (f == nullptr) {
        ESP_LOGE("JSON", "could not open file %s", tmp.c_str());
        return;
    }
    const size_t len = out.GetSize();
    const bool written = fwrite(out.GetString(), 1, len, f) == len;
    const bool closed = fclose(f) == 0;
    std::error_code ec;
    if (!written || !closed) {
        ESP_LOGE("JSON", "could not write file %s", tmp.c_str());
        std::filesystem::remove(tmp, ec);
        return;
    }
    // Replaces the target in one step (also on Windows, where std::filesystem::rename overwrites)
    std::filesystem::rename(tmp, fn, ec);
    if (ec) {
        ESP_LOGE("JSON", "could not replace %s: %s", fn.c_str(), ec.message().c_str());
        std::filesystem::remove(tmp, ec);
    }
}

void CTAG::SP::ctagDataModelBase::printJSON(Value &v) {
    StringBuffer buffer;
    Writer<StringBuffer> writer(buffer);
    v.Accept(writer);
    ESP_LOGW("Model", "JSON string %s", buffer.GetString());
}

CTAG::SP::ctagDataModelBase::ctagDataModelBase() {
    buffer = (char *) heap_caps_malloc(MB_BUF_SZ, MALLOC_CAP_SPIRAM);
    if (buffer == nullptr) ESP_LOGE("Model Base", "Fatal: Out of mem!");
}

CTAG::SP::ctagDataModelBase::~ctagDataModelBase() {
    heap_caps_free(buffer);
}
