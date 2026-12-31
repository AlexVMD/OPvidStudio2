// Argos/NLLB worker. Each request and response is a UTF-8 token line.
#define NOMINMAX
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <fcntl.h>
#include <io.h>

#include <filesystem>
#include <iostream>
#include <stdexcept>
#include <string>
#include <string_view>
#include <vector>
#include <ctranslate2/translator.h>

namespace {
constexpr size_t max_tokens = 1024;
constexpr size_t max_bytes = 1024 * 1024;

struct Languages {
    std::string source;
    std::string target;

    bool nllb() const { return !source.empty(); }
};

std::string language(std::wstring_view code) {
    // Only directions supported by OPvid. Validate before opening any model.
    for (std::wstring_view allowed : {
             L"rus_Cyrl", L"eng_Latn", L"ukr_Cyrl", L"deu_Latn", L"fra_Latn",
             L"spa_Latn", L"ita_Latn", L"por_Latn", L"pol_Latn", L"tur_Latn",
             L"jpn_Jpan"}) {
        if (allowed == code) {
            std::string ascii;
            for (const auto c : allowed)
                ascii += static_cast<char>(c);
            return ascii;
        }
    }
    return {};
}

void check_vocabulary(const ctranslate2::Translator& translator, const Languages& pair) {
    const auto& model = translator.get_first_replica().model();
    const auto* seq = dynamic_cast<const ctranslate2::models::SequenceToSequenceModel*>(model.get());
    if (!seq || !seq->num_source_vocabularies()
        || !seq->get_source_vocabulary().contains(pair.source)
        || !seq->get_source_vocabulary().contains("</s>")
        || !seq->get_target_vocabulary().contains(pair.target))
        throw std::runtime_error("NLLB vocabulary does not support this language pair");
}

void validate_line(const std::string& line) {
    if (line.empty())
        return;
    if (line.size() > max_bytes || line.front() == ' ' || line.back() == ' '
        || line.find("  ") != std::string::npos
        || !MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, line.data(),
                                static_cast<int>(line.size()), nullptr, 0))
        throw std::runtime_error("Invalid UTF-8 token line");
    for (unsigned char c : line)
        if (c < 32 || c == 127)
            throw std::runtime_error("Control character in token line");
}

std::vector<std::string> split(const std::string& line) {
    validate_line(line);
    std::vector<std::string> input;
    for (size_t pos = 0; pos < line.size();) {
        if (input.size() == max_tokens)
            throw std::runtime_error("Input exceeds 1024 tokens");
        auto end = line.find(' ', pos);
        input.emplace_back(line, pos, end - pos);
        if (end == std::string::npos)
            break;
        pos = end + 1;
    }
    return input;
}

std::string translate(ctranslate2::Translator& translator,
                      const ctranslate2::TranslationOptions& options,
                      const Languages& pair,
                      const std::string& line) {
    if (line.empty())
        return {};
    auto input = split(line);
    if (pair.nllb()) {
        if (input.size() > max_tokens - 2)
            throw std::runtime_error("NLLB input exceeds 1022 tokens");
        input.emplace_back("</s>");
        input.push_back(pair.source);
    }
    const auto batch = pair.nllb()
        ? translator.translate_batch({input}, {{pair.target}}, options)
        : translator.translate_batch({input}, options);
    const auto& tokens = batch.at(0).output();
    if (tokens.empty() || tokens.size() >= options.max_decoding_length)
        throw std::runtime_error("Empty or incomplete translation");
    std::string output;
    for (const auto& token : tokens) {
        if (pair.nllb() && (token == pair.target || token == "</s>"
                            || token == "<unk>" || token == "<pad>"))
            continue;
        if (token.empty() || token.find(' ') != std::string::npos)
            throw std::runtime_error("Invalid output token");
        if (!output.empty())
            output += ' ';
        output += token;
    }
    if (output.empty())
        throw std::runtime_error("Translation contains only special tokens");
    validate_line(output);
    return output;
}
}

int wmain(int argc, wchar_t** argv) {
    if ((argc != 2 && argc != 4) || !argv[1][0]) {
        std::cerr << "Usage: ct2-bridge.exe MODEL_DIRECTORY [SOURCE_CODE TARGET_CODE]\n";
        return 2;
    }
    try {
        Languages pair;
        if (argc == 4) {
            pair = {language(argv[2]), language(argv[3])};
            if (pair.source.empty() || pair.target.empty() || pair.source == pair.target) {
                std::cerr << "Invalid or identical NLLB language codes\n";
                return 2;
            }
        }
        _setmode(_fileno(stdin), _O_BINARY);
        _setmode(_fileno(stdout), _O_BINARY);
        ctranslate2::ReplicaPoolConfig pool;
        pool.num_threads_per_replica = 2;
        ctranslate2::Translator translator(
            std::filesystem::path(argv[1]).u8string(), ctranslate2::Device::CPU,
            ctranslate2::ComputeType::DEFAULT, {0}, false, pool);
        if (pair.nllb())
            check_vocabulary(translator, pair);
        ctranslate2::TranslationOptions options;
        options.beam_size = 4;
        options.max_input_length = 0;  // split rejects oversized inputs instead of truncating.
        options.max_decoding_length = 512;
        options.replace_unknowns = !pair.nllb();
        options.length_penalty = pair.nllb() ? 1.0f : 0.2f;
        std::string line;
        while (std::getline(std::cin, line)) {
            if (!line.empty() && line.back() == '\r')
                line.pop_back();
            std::cout << translate(translator, options, pair, line) << '\n' << std::flush;
            if (!std::cout)
                return 3;
        }
        return std::cin.eof() ? 0 : 3;
    } catch (const std::exception& e) {
        std::cerr << "ct2-bridge: " << e.what() << '\n';
        return 1;
    }
}
