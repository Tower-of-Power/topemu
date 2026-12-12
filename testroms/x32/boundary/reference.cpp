// SPDX-License-Identifier: MPL-2.0
// Standalone client of the reference's public platform and debugger interfaces.
#include <algorithm>
#include <ares/ares.hpp>
#include <array>
#include <atomic>
#include <chrono>
#include <cmath>
#include <condition_variable>
#include <cstdint>
#include <cstdlib>
#include <fstream>
#include <iostream>
#include <mia/mia.hpp>
#include <mutex>
#include <set>
#include <sstream>
#include <string>
#include <vector>
namespace ares::MegaDrive {
auto load(Node::System &, string) -> bool;
auto option(string, string) -> bool;
auto enumerate() -> std::vector<string>;
} // namespace ares::MegaDrive
struct Runner : ares::Platform {
  std::shared_ptr<mia::Pak> machine, game;
  std::mutex lock;
  std::condition_variable done;
  uint64_t frames = 0, picture = 0, active = 0, polls = 0, audio_samples = 0,
           audio_active = 0, audio_hash = 0;
  struct Level {
    int lo = 32767, hi = -32768;
    uint64_t count = 0;
  };
  std::array<Level, 4> levels{};
  std::vector<ares::Node::Audio::Stream> streams;
  unsigned pad = 0;
  std::atomic<unsigned> field{0};
  const char *shots = std::getenv("BOUNDARY_SHOTS");
  auto pak(ares::Node::Object n)
      -> std::shared_ptr<nall::vfs::directory> override {
    return n->cast<ares::Node::System>() ? machine->pak : game->pak;
  }
  static uint64_t fold(uint64_t a, uint32_t b) {
    return (a ^ b) * 1099511628211ULL;
  }
  void video(ares::Node::Video::Screen, const uint32_t *pixels, uint32_t pitch,
             uint32_t w, uint32_t h) override {
    uint64_t hash = 14695981039346656037ULL, n = 0;
    for (unsigned y = 0; y < h; y++)
      for (unsigned x = 0; x < w; x++) {
        uint32_t p = pixels[y * (pitch / 4) + x] & 0xffffff;
        n += p != 0;
        hash = fold(hash, p);
      }
    std::lock_guard guard(lock);
    frames++;
    picture = hash;
    active = n;
    done.notify_one();
    auto tick = field.load();
    if (shots &&
        (tick % 60 == 0 || tick == 751 || tick == 1351 || tick == 571)) {
      std::ofstream out(std::string(shots) + "/" + std::to_string(tick) +
                            ".ppm",
                        std::ios::binary);
      unsigned step = w > 512 ? 4 : 2;
      out << "P6\n" << (w + step - 1) / step << " " << (h + 1) / 2 << "\n255\n";
      for (unsigned y = 0; y < h; y += 2)
        for (unsigned x = 0; x < w; x += step) {
          auto c = pixels[y * (pitch / 4) + x];
          char rgb[] = {char(c >> 16), char(c >> 8), char(c)};
          out.write(rgb, 3);
        }
    }
  }
  void audio(ares::Node::Audio::Stream s) override {
    auto at = std::find(streams.begin(), streams.end(), s);
    if (at == streams.end())
      return;
    auto &level = levels.at(at - streams.begin());
    double v[16] = {};
    while (s->pending()) {
      auto channels = s->read(v);
      audio_samples++;
      level.count++;
      for (unsigned i = 0; i < channels; i++) {
        auto q = static_cast<int32_t>(
            std::lround(std::clamp(v[i], -1., 1.) * 32767));
        level.lo = std::min(level.lo, q);
        level.hi = std::max(level.hi, q);
        audio_hash = fold(audio_hash, static_cast<uint32_t>(q));
        audio_active += q != 0;
      }
    }
  }
  void input(ares::Node::Input::Input i) override {
    if (auto b = i->cast<ares::Node::Input::Button>()) {
      static constexpr const char *names[] = {"Start", "A",    "B",    "C",
                                              "Up",    "Down", "Left", "Right"};
      auto k = std::find_if(std::begin(names), std::end(names),
                            [&](auto n) { return b->name() == n; });
      bool down =
          k != std::end(names) && (pad & (1u << (k - std::begin(names))));
      b->setValue(down);
      polls += down;
    }
  }
};
#ifdef SH_CENSUS
// GNU ld wraps the board's call into the CPU. Count before entering it,
// even if an access suspends this instruction across a video callback.
static void *first_cpu;
static uint64_t attempts[2];
extern "C" void __real__ZN4ares3SH211instructionEv(void *);
extern "C" void __wrap__ZN4ares3SH211instructionEv(void *cpu) {
  if (!first_cpu)
    first_cpu = cpu;
  ++attempts[cpu != first_cpu];
  __real__ZN4ares3SH211instructionEv(cpu);
}
#endif

int main(int argc, char **argv) {
  if (argc != 5 && argc != 6) {
    std::cerr << "usage: oracle CART interpreter|recompiler FIELDS MOVIE "
                 "[SH-FIRMWARE-DIR]\n";
    return 1;
  }
  Runner r;
  ares::platform = &r;
  r.machine = mia::System::create("Mega 32X");
  r.game = mia::Medium::create("Mega 32X");
  if (!r.machine || !r.game)
    return 2;
  r.machine->load();
  r.game->load(argv[1]);
  if (!r.machine->pak || !r.game->pak)
    return 2;
  // Identify the system resources actually supplied by MIA before any
  // authored SH boot overlays. Only fingerprints leave the VFS.
  for (const auto &node : *r.machine->pak) {
    auto content = r.machine->pak->read(node->name());
    if (!content || !content->size())
      continue;
    uint64_t hash = 14695981039346656037ULL;
    for (uint64_t i = 0; i < content->size(); ++i)
      hash = Runner::fold(hash, content->data()[i]);
    std::cerr << "resource " << node->name().data() << " " << content->size()
              << " " << hash << "\n";
  }
  if (argc == 6) {
    for (auto [file, resource] : {std::pair{"master.bin", "sh2.boot.mrom"},
                                  std::pair{"slave.bin", "sh2.boot.srom"}}) {
      auto bytes = nall::file::read({argv[5], "/", file});
      auto dest = r.machine->pak->read(resource);
      if (!dest || bytes.size() != dest->size()) {
        std::cerr << "firmware slot unavailable " << resource << "\n";
        return 2;
      }
      r.machine->pak->remove(dest);
      r.machine->pak->append(resource, bytes);
    }
  }
  bool interpreter = std::string(argv[2]) == "interpreter";
  if (!interpreter && std::string(argv[2]) != "recompiler")
    return 2;
  if (!ares::MegaDrive::option("Recompiler", interpreter ? "false" : "true")) {
    std::cerr << "reference rejected Recompiler option\n";
    return 2;
  }
  ares::Node::System root;
  if (!ares::MegaDrive::load(root, "[Sega] Mega 32X (NTSC-U)")) {
    for (auto n : ares::MegaDrive::enumerate())
      std::cerr << n.data() << "\n";
    return 3;
  }
  for (auto p : root->find<ares::Node::Port>()) {
    if (p->name() == "Cartridge Slot") {
      p->allocate();
      p->connect();
    }
    if (p->name() == "Controller Port 1") {
      p->allocate("Control Pad");
      p->connect();
    }
  }
  auto buttons = root->find<ares::Node::Input::Button>();
  if (std::none_of(buttons.begin(), buttons.end(),
                   [](auto n) { return n->name() == "Start"; })) {
    std::cerr << "no controller buttons\n";
    return 5;
  }
  std::ifstream movie(argv[4]);
  if (!movie)
    return 2;
  unsigned f = 0, mask = 0;
  bool has = bool(movie >> f >> mask);
  r.streams = root->find<ares::Node::Audio::Stream>();
  for (auto s : r.streams)
    std::cerr << "audio " << s->parent().lock()->name().data() << " "
              << s->name().data() << "\n";
  if (r.streams.empty() || r.streams.size() > r.levels.size())
    return 6;
  std::set<unsigned> checkpoints;
  if (auto path = std::getenv("BOUNDARY_CHECKS")) {
    std::ifstream reader(path);
    unsigned i;
    while (reader >> i)
      checkpoints.insert(i);
  }
  auto memories = root->find<ares::Node::Debugger::Memory>();
  root->power();
  const auto fields = std::stoul(argv[3]);
  for (unsigned tick = 0; tick < fields; tick++) {
    if (has && tick == f) {
      r.pad = mask;
      has = bool(movie >> f >> mask);
    }
    r.levels = {};
    r.audio_samples = r.audio_active = r.polls = 0;
    r.audio_hash = 14695981039346656037ULL;
    r.field = tick;
#ifdef SH_CENSUS
    attempts[0] = attempts[1] = 0;
#endif
    root->run();
#ifdef SH_CENSUS
    std::cerr << "attempts " << tick << " " << attempts[0] << " " << attempts[1] << "\n";
#endif
    std::unique_lock guard(r.lock);
    if (!r.done.wait_for(guard, std::chrono::seconds(5),
                         [&] { return r.frames >= uint64_t(tick) + 1; }) ||
        r.frames != uint64_t(tick) + 1) {
      std::cerr << "missing or duplicate video callback at field " << tick
                << " count " << r.frames << "\n";
      return 4;
    }
    std::cout << tick << " " << r.frames << " " << r.picture << " " << r.active
              << " " << r.polls << " " << r.audio_samples << " "
              << r.audio_active << " " << r.audio_hash;
    for (size_t i = 0; i < r.streams.size(); i++)
      std::cout << " " << r.levels[i].count << " "
                << std::max(0, r.levels[i].hi - r.levels[i].lo);
    std::cout << "\n";
    if (checkpoints.contains(tick)) {
      for (auto mem : memories) {
        if (mem->name() != "32X DRAM" && mem->name() != "32X CRAM" &&
            mem->name() != "VDP VRAM" && mem->name() != "VDP CRAM")
          continue;
        uint64_t hash = 14695981039346656037ULL;
        for (unsigned i = 0; i < mem->size(); i++)
          hash = Runner::fold(hash, mem->read(i));
        std::cout << "memory-hash " << tick << " " << mem->name().data() << " "
                  << hash << "\n";
      }
    }
  }
  for (auto n : root->find<ares::Node::Debugger::Memory>()) {
    if (argc == 6 && n->name() == "32X SDRAM") {
      std::cout << "result";
      for (unsigned i = 0; i < 18; i += 2)
        std::cout << " " << ((n->read(0x3e00 + i) << 8) | n->read(0x3e01 + i));
      std::cout << "\n";
    }
  }
  root->unload();
}
