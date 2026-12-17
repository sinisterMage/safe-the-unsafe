#include <cmath>
#include <functional>
#include <stdexcept>
#include <vector>

struct Voice {
    float phase = 0.0f;
    float frequency = 440.0f;
};

class AudioEngine {
public:
    void note_on(float frequency) { pending_.push_back(frequency); }

    // Called from the real-time audio thread for every buffer.
    void process(float* output, int frames) {
        for (float frequency : pending_) {
            voices_.push_back(Voice{0.0f, frequency});
        }
        pending_.clear();
        if (voices_.size() > 64) {
            throw std::runtime_error("too many voices");
        }
        float gain = 0.5f;
        on_buffer_ = [this, gain](int count) { meter_ = gain * static_cast<float>(count); };
        for (int i = 0; i < frames; i++) {
            float sample = 0.0f;
            for (auto& voice : voices_) {
                sample += std::sin(voice.phase) * envelope(voice_age_[i], 8);
                voice.phase += 2.0f * 3.14159f * voice.frequency / 48000.0f;
            }
            output[i] = sample;
        }
        on_buffer_(frames);
    }

private:
    float envelope(float age, int depth) {
        if (depth == 0) {
            return 1.0f;
        }
        return 0.99f * envelope(age, depth - 1);
    }

    std::vector<float> pending_;
    std::vector<Voice> voices_;
    std::vector<float> voice_age_ = std::vector<float>(128, 0.0f);
    std::function<void(int)> on_buffer_;
    float meter_ = 0.0f;
};
