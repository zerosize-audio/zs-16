// Replacement for the upstream helpers/ctagSampleRomModel.cpp used by the desktop VST3/CLAP
// builds. Differences from upstream:
//   * paths are built from the runtime CTAG::RESOURCES::sdcardRoot instead of the hardcoded
//     "../../sdcard_image";
//   * kit files are resolved user-dir-first, then factory; WAV names are matched as .wav or .WAV;
//   * live user-WAV overrides (ctag_vst_register_user_wav) and an active sample-bank override
//     (ctag_vst_set_active_sample_bank) layered over the kit descriptors.
//
// Threading: everything in this file reads process-global state (sdcardRoot, the overrides
// below). ctag_ffi.cpp guarantees that every caller holds the global sample-state lock
// (g_sample_mutex): shared for readers, exclusive for mutators. g_srom_model_mutex is an extra
// inner lock for the override tables. Nothing here runs at audio rate: sound processors only
// touch the ctagSampleRom static slice tables, never this model.

#include "helpers/ctagSampleRomModel.hpp"
#include "ctagResources.hpp"
#include "ctag_vst_internal.h"
#include "rapidjson/writer.h"

#include <cstdio>
#include <exception>
#include <filesystem>
#include <map>
#include <mutex>
#include <string>
#include <system_error>
#include <vector>

#define SAMPLE_ROM_DEFINITION_FILE "sample_rom.json"

namespace {

struct UserWavOverride {
    std::string full_path;
    uint32_t nsamples = 0;
    uint32_t data_offset = 44;
    std::string display_name;
};

std::mutex g_srom_model_mutex;
int g_override_wt_bank = -1;
int g_override_smp_bank = -1;
std::map<uint32_t, UserWavOverride> g_user_sample_overrides;

std::string sdcard_root() {
    return CTAG::RESOURCES::sdcardRoot;
}

std::string user_kits_dir() {
    return sdcard_root() + "/user/kits";
}

std::string factory_kits_dir() {
    return sdcard_root() + "/factory/kits";
}

bool path_exists(const std::string &path) {
    std::error_code ec;
    return std::filesystem::exists(path, ec) && !ec;
}

std::string resolve_kit_file(const std::string &filename) {
    std::string userKit = user_kits_dir() + "/" + filename;
    if (path_exists(userKit)) return userKit;
    return factory_kits_dir() + "/" + filename;
}

std::string resolve_wav_case_insensitive(const std::string &dir, const std::string &stem) {
    // Check if stem already has .wav / .WAV extension
    if (stem.size() >= 4) {
        std::string tail = stem.substr(stem.size() - 4);
        if (tail == ".wav" || tail == ".WAV") {
            std::string direct = dir + "/" + stem;
            if (path_exists(direct)) return direct;
        }
    }
    std::string lower = dir + "/" + stem + ".wav";
    if (path_exists(lower)) return lower;
    std::string upper = dir + "/" + stem + ".WAV";
    if (path_exists(upper)) return upper;
    return lower;
}

void log_exception(const char *fn, const char *what) noexcept {
    std::fprintf(stderr, "[tbd16-dsp] %s: C++ exception: %s\n", fn, what ? what : "unknown");
}

} // namespace

// Exception barrier: nothing may unwind across the C ABI.
extern "C" {

int ctag_vst_set_active_sample_bank(int bank_index) {
    try {
        std::lock_guard<std::mutex> lk(g_srom_model_mutex);
        g_override_smp_bank = bank_index;
        return 0;
    } catch (const std::exception &e) {
        log_exception(__func__, e.what());
    } catch (...) {
        log_exception(__func__, nullptr);
    }
    return -99;
}

int ctag_vst_register_user_wav(uint32_t sample_slot, const char *full_path, uint32_t nsamples, uint32_t data_offset, const char *display_name) {
    try {
        std::lock_guard<std::mutex> lk(g_srom_model_mutex);
        if (!full_path || full_path[0] == '\0' || nsamples == 0) {
            g_user_sample_overrides.erase(sample_slot);
            return 0;
        }
        UserWavOverride ov;
        ov.full_path = full_path;
        ov.nsamples = nsamples;
        ov.data_offset = data_offset;
        ov.display_name = display_name ? display_name : "UserSample";
        g_user_sample_overrides[sample_slot] = std::move(ov);
        return 0;
    } catch (const std::exception &e) {
        log_exception(__func__, e.what());
    } catch (...) {
        log_exception(__func__, nullptr);
    }
    return -99;
}

} // extern "C"

using namespace CTAG::SP;

ctagSampleRomModel::ctagSampleRomModel() {
    std::string readPath = resolve_kit_file(SAMPLE_ROM_DEFINITION_FILE);
    loadJSON(sample_rom, readPath);
    sampleRomDescFileName_ = user_kits_dir() + "/" + std::string(SAMPLE_ROM_DEFINITION_FILE);
    LoadActiveWTBankDescriptor();
    LoadActiveSampleBankDescriptor();
}

bool ctagSampleRomModel::IsSampleRomSDValid() {
    std::string root = sdcard_root();
    if (root.empty()) return false;
    std::error_code ec;
    if (!std::filesystem::is_directory(root, ec) || ec) return false;
    return path_exists(resolve_kit_file(SAMPLE_ROM_DEFINITION_FILE));
}

uint32_t ctagSampleRomModel::GetTotalNumberWTBanks() {
    if (!sample_rom.IsObject() || !sample_rom.HasMember("wt_banks") || !sample_rom["wt_banks"].IsArray()) return 0;
    return sample_rom["wt_banks"].GetArray().Size();
}

uint32_t ctagSampleRomModel::GetTotalNumberSampleBanks() {
    if (!sample_rom.IsObject() || !sample_rom.HasMember("smp_banks") || !sample_rom["smp_banks"].IsArray()) return 0;
    return sample_rom["smp_banks"].GetArray().Size();
}

std::string ctagSampleRomModel::GetFilenameWTBankByIndex(const uint32_t index) {
    if (!sample_rom.IsObject() || !sample_rom.HasMember("wt_banks") || !sample_rom["wt_banks"].IsArray()) return "";
    if (index >= sample_rom["wt_banks"].GetArray().Size()) return "";
    return resolve_kit_file(sample_rom["wt_banks"].GetArray()[index].GetString());
}

std::string ctagSampleRomModel::GetFilenameSampleBankByIndex(const uint32_t index) {
    if (!sample_rom.IsObject() || !sample_rom.HasMember("smp_banks") || !sample_rom["smp_banks"].IsArray()) return "";
    if (index >= sample_rom["smp_banks"].GetArray().Size()) return "";
    return resolve_kit_file(sample_rom["smp_banks"].GetArray()[index].GetString());
}

std::string ctagSampleRomModel::GetSampleRomDescriptorJSON() {
    json.Clear();
    Writer<StringBuffer> writer(json);
    sample_rom.Accept(writer);
    return json.GetString();
}

void ctagSampleRomModel::SetActiveWTBankIndex(const uint32_t index) {
    if (index >= GetTotalNumberWTBanks()) return;
    {
        std::lock_guard<std::mutex> lk(g_srom_model_mutex);
        g_override_wt_bank = static_cast<int>(index);
    }
    loadJSON(desc_wt, GetFilenameWTBankByIndex(index));
}

void ctagSampleRomModel::SetActiveSampleBankIndex(const uint32_t index) {
    if (index >= GetTotalNumberSampleBanks()) return;
    {
        std::lock_guard<std::mutex> lk(g_srom_model_mutex);
        g_override_smp_bank = static_cast<int>(index);
    }
    loadJSON(desc_smp, GetFilenameSampleBankByIndex(index));
}

void ctagSampleRomModel::LoadActiveWTBankDescriptor() {
    loadJSON(desc_wt, GetFilenameWTBankByIndex(GetActiveWTBankIndex()));
}

void ctagSampleRomModel::LoadActiveSampleBankDescriptor() {
    loadJSON(desc_smp, GetFilenameSampleBankByIndex(GetActiveSampleBankIndex()));
}

uint32_t ctagSampleRomModel::GetActiveWTBankIndex() {
    std::lock_guard<std::mutex> lk(g_srom_model_mutex);
    if (g_override_wt_bank >= 0) return static_cast<uint32_t>(g_override_wt_bank);
    if (!sample_rom.IsObject() || !sample_rom.HasMember("active_wt_bank") || !sample_rom["active_wt_bank"].IsUint()) return 0;
    return sample_rom["active_wt_bank"].GetUint();
}

uint32_t ctagSampleRomModel::GetActiveSampleBankIndex() {
    std::lock_guard<std::mutex> lk(g_srom_model_mutex);
    if (g_override_smp_bank >= 0) return static_cast<uint32_t>(g_override_smp_bank);
    if (!sample_rom.IsObject() || !sample_rom.HasMember("active_smp_bank") || !sample_rom["active_smp_bank"].IsUint()) return 0;
    return sample_rom["active_smp_bank"].GetUint();
}

void ctagSampleRomModel::AddWTBank(const std::string &filename) {
    if (!sample_rom.IsObject() || !sample_rom.HasMember("wt_banks") || !sample_rom["wt_banks"].IsArray()) return;
    Value fn(kStringType);
    fn.SetString(filename, sample_rom.GetAllocator());
    sample_rom["wt_banks"].PushBack(fn, sample_rom.GetAllocator());
}

void ctagSampleRomModel::AddSampleBank(const std::string &filename) {
    if (!sample_rom.IsObject() || !sample_rom.HasMember("smp_banks") || !sample_rom["smp_banks"].IsArray()) return;
    Value fn(kStringType);
    fn.SetString(filename, sample_rom.GetAllocator());
    sample_rom["smp_banks"].PushBack(fn, sample_rom.GetAllocator());
}

void ctagSampleRomModel::RemoveWTBank(const uint32_t index) {
    if (!sample_rom.IsObject() || !sample_rom.HasMember("wt_banks") || !sample_rom["wt_banks"].IsArray()) return;
    if (index >= sample_rom["wt_banks"].GetArray().Size()) return;
    sample_rom["wt_banks"].Erase(sample_rom["wt_banks"].Begin() + index);
}

void ctagSampleRomModel::RemoveSampleBank(const uint32_t index) {
    if (!sample_rom.IsObject() || !sample_rom.HasMember("smp_banks") || !sample_rom["smp_banks"].IsArray()) return;
    if (index >= sample_rom["smp_banks"].GetArray().Size()) return;
    sample_rom["smp_banks"].Erase(sample_rom["smp_banks"].Begin() + index);
}

uint32_t ctagSampleRomModel::GetTotalNumberWTSlices() {
    if (!desc_wt.IsArray()) return 0;
    return desc_wt.GetArray().Size();
}

uint32_t ctagSampleRomModel::GetTotalNumberSampleSlices() {
    uint32_t base = desc_smp.IsArray() ? desc_smp.GetArray().Size() : 0;
    std::lock_guard<std::mutex> lk(g_srom_model_mutex);
    for (const auto &kv : g_user_sample_overrides) {
        if (kv.first + 1 > base) base = kv.first + 1;
    }
    return base;
}

uint32_t ctagSampleRomModel::GetTotalNumberWTSamples() {
    uint32_t total = 0;
    if (desc_wt.IsArray()) {
        for (auto &v : desc_wt.GetArray()) {
            if (v.IsObject() && v.HasMember("nsamples") && v["nsamples"].IsUint()) {
                total += v["nsamples"].GetUint();
            }
        }
    }
    return total;
}

uint32_t ctagSampleRomModel::GetTotalNumberSampleSamples() {
    uint32_t count = GetTotalNumberSampleSlices();
    uint32_t total = 0;
    for (uint32_t i = 0; i < count; i++) {
        total += GetSampleSliceSize(i);
    }
    return total;
}

std::string ctagSampleRomModel::GetFilenameForWTSlice(uint32_t slice) {
    if (!desc_wt.IsArray() || slice >= desc_wt.GetArray().Size()) return "";
    Value &v = desc_wt[slice];
    if (!v.IsObject() || !v.HasMember("filename") || !v["filename"].IsString()) return "";
    std::string stem = v["filename"].GetString();
    if (v.HasMember("path") && v["path"].IsString()) {
        std::string dir = sdcard_root() + "/" + std::string(v["path"].GetString());
        return resolve_wav_case_insensitive(dir, stem);
    }
    return stem;
}

std::string ctagSampleRomModel::GetFilenameForSampleSlice(uint32_t slice) {
    {
        std::lock_guard<std::mutex> lk(g_srom_model_mutex);
        auto it = g_user_sample_overrides.find(slice);
        if (it != g_user_sample_overrides.end()) {
            return it->second.full_path;
        }
    }
    if (!desc_smp.IsArray() || slice >= desc_smp.GetArray().Size()) return "";
    Value &v = desc_smp[slice];
    if (!v.IsObject() || !v.HasMember("filename") || !v["filename"].IsString()) return "";
    std::string stem = v["filename"].GetString();
    if (v.HasMember("path") && v["path"].IsString()) {
        std::string dir = sdcard_root() + "/" + std::string(v["path"].GetString());
        return resolve_wav_case_insensitive(dir, stem);
    }
    return stem;
}

uint32_t ctagSampleRomModel::GetDataOffsetForWTSlice(uint32_t slice) {
    uint32_t offset = 44;
    if (desc_wt.IsArray() && slice < desc_wt.GetArray().Size()) {
        Value &v = desc_wt[slice];
        if (v.IsObject() && v.HasMember("offset") && v["offset"].IsUint()) {
            offset = v["offset"].GetUint();
        }
    }
    return offset;
}

uint32_t ctagSampleRomModel::GetDataOffsetForSampleSlice(uint32_t slice) {
    {
        std::lock_guard<std::mutex> lk(g_srom_model_mutex);
        auto it = g_user_sample_overrides.find(slice);
        if (it != g_user_sample_overrides.end()) {
            return it->second.data_offset;
        }
    }
    uint32_t offset = 44;
    if (desc_smp.IsArray() && slice < desc_smp.GetArray().Size()) {
        Value &v = desc_smp[slice];
        if (v.IsObject() && v.HasMember("offset") && v["offset"].IsUint()) {
            offset = v["offset"].GetUint();
        }
    }
    return offset;
}

uint32_t ctagSampleRomModel::GetWTSliceSize(uint32_t slice) {
    if (desc_wt.IsArray() && slice < desc_wt.GetArray().Size()) {
        Value &v = desc_wt[slice];
        if (v.IsObject() && v.HasMember("nsamples") && v["nsamples"].IsUint()) {
            return v["nsamples"].GetUint();
        }
    }
    return 0;
}

uint32_t ctagSampleRomModel::GetSampleSliceSize(uint32_t slice) {
    {
        std::lock_guard<std::mutex> lk(g_srom_model_mutex);
        auto it = g_user_sample_overrides.find(slice);
        if (it != g_user_sample_overrides.end()) {
            return it->second.nsamples;
        }
    }
    if (desc_smp.IsArray() && slice < desc_smp.GetArray().Size()) {
        Value &v = desc_smp[slice];
        if (v.IsObject() && v.HasMember("nsamples") && v["nsamples"].IsUint()) {
            return v["nsamples"].GetUint();
        }
    }
    return 0;
}

int16_t ctagSampleRomModel::GetBankIndexFromBankName(const std::string &bankName) {
    if (!sample_rom.IsObject() || !sample_rom.HasMember("smp_bank_names") || !sample_rom["smp_bank_names"].IsArray()) return -1;
    auto arr = sample_rom["smp_bank_names"].GetArray();
    for (rapidjson::SizeType i = 0; i < arr.Size(); i++) {
        if (arr[i].IsString() && bankName == arr[i].GetString()) {
            return static_cast<int16_t>(i);
        }
    }
    return -1;
}

int16_t ctagSampleRomModel::GetBankIndexFromFileName(const std::string &fileName) {
    if (!sample_rom.IsObject() || !sample_rom.HasMember("smp_banks") || !sample_rom["smp_banks"].IsArray()) return -1;
    auto arr = sample_rom["smp_banks"].GetArray();
    for (rapidjson::SizeType i = 0; i < arr.Size(); i++) {
        if (arr[i].IsString() && fileName == arr[i].GetString()) {
            return static_cast<int16_t>(i);
        }
    }
    return -1;
}

std::string ctagSampleRomModel::GetKitIndexJSON() {
    if (!sample_rom.IsObject() || !sample_rom.HasMember("smp_banks") || !sample_rom.HasMember("smp_bank_names")) return "{}";
    if (!sample_rom["smp_banks"].IsArray() || !sample_rom["smp_bank_names"].IsArray()) return "{}";

    auto ids = sample_rom["smp_banks"].GetArray();
    auto names = sample_rom["smp_bank_names"].GetArray();
    rapidjson::Document doc;
    doc.SetObject();
    rapidjson::Value kits(kArrayType);
    for (rapidjson::SizeType i = 0; i < ids.Size() && i < names.Size(); i++) {
        if (ids[i].IsString() && names[i].IsString()) {
            rapidjson::Value obj(kObjectType);
            obj.AddMember("id", rapidjson::Value(ids[i].GetString(), doc.GetAllocator()), doc.GetAllocator());
            obj.AddMember("name", rapidjson::Value(names[i].GetString(), doc.GetAllocator()), doc.GetAllocator());
            kits.PushBack(obj, doc.GetAllocator());
        }
    }
    doc.AddMember("kits", kits, doc.GetAllocator());
    StringBuffer sb;
    Writer<StringBuffer> writer(sb);
    doc.Accept(writer);
    return sb.GetString();
}

std::string ctagSampleRomModel::GetActiveKitBankIndexJSON() {
    if (!sample_rom.IsObject() || !desc_smp.IsArray()) return "{}";
    static const int SLICES_PER_BANK = 32;
    std::vector<std::string> bankNames;
    int kitIdx = static_cast<int>(GetActiveSampleBankIndex());
    if (sample_rom.HasMember("smp_bank_meta") && sample_rom["smp_bank_meta"].IsArray()) {
        auto metaArr = sample_rom["smp_bank_meta"].GetArray();
        if (kitIdx >= 0 && static_cast<rapidjson::SizeType>(kitIdx) < metaArr.Size()) {
            auto &meta = metaArr[kitIdx];
            if (meta.IsObject() && meta.HasMember("banks") && meta["banks"].IsArray()) {
                for (auto &b : meta["banks"].GetArray()) {
                    bankNames.push_back((b.HasMember("name") && b["name"].IsString()) ? b["name"].GetString() : "");
                }
            }
        }
    }
    int numBanks = std::max<int>(1, static_cast<int>(bankNames.size()));
    rapidjson::Document doc;
    doc.SetObject();
    rapidjson::Value banks(kArrayType);
    for (int b = 0; b < numBanks; b++) {
        std::string name = (b < static_cast<int>(bankNames.size()) && !bankNames[b].empty())
                               ? bankNames[b]
                               : "Bank " + std::to_string(b + 1);
        rapidjson::Value obj(kObjectType);
        obj.AddMember("index", b, doc.GetAllocator());
        obj.AddMember("name", rapidjson::Value(name.c_str(), doc.GetAllocator()), doc.GetAllocator());
        obj.AddMember("startIndex", b * SLICES_PER_BANK, doc.GetAllocator());
        obj.AddMember("sampleCount", 0, doc.GetAllocator());
        banks.PushBack(obj, doc.GetAllocator());
    }
    uint32_t totalSlots = GetTotalNumberSampleSlices();
    rapidjson::Value samples(kArrayType);
    for (uint32_t i = 0; i < totalSlots; i++) {
        std::string name;
        {
            std::lock_guard<std::mutex> lk(g_srom_model_mutex);
            auto it = g_user_sample_overrides.find(i);
            if (it != g_user_sample_overrides.end()) {
                name = it->second.display_name;
            }
        }
        if (name.empty() && i < desc_smp.GetArray().Size()) {
            auto &entry = desc_smp[i];
            if (entry.IsObject() && entry.HasMember("filename") && entry["filename"].IsString()) {
                name = entry["filename"].GetString();
            }
        }
        if (!name.empty()) {
            int b = static_cast<int>(i) / SLICES_PER_BANK;
            if (b < numBanks) {
                banks[b]["sampleCount"].SetInt(banks[b]["sampleCount"].GetInt() + 1);
            }
        }
        samples.PushBack(rapidjson::Value(name.c_str(), doc.GetAllocator()), doc.GetAllocator());
    }
    doc.AddMember("banks", banks, doc.GetAllocator());
    doc.AddMember("samples", samples, doc.GetAllocator());
    StringBuffer sb;
    Writer<StringBuffer> writer(sb);
    doc.Accept(writer);
    return sb.GetString();
}
