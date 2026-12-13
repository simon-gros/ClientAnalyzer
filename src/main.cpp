#include "Scanner.h"
#include "Actions.h"
#include <iostream>
#include <string>
#include <string_view>

namespace {
class InteractionLayer {
    ActionLog log{std::cout};
public:
    void ExecuteAction(Vector2 target, std::string_view action) {
        std::cout << "[INTERACTION] Simulated " << action << ": ";
        log.click(target);
    }
    void ExecuteKeyAction(char key) { log.key(key); }
};

class Replay {
    Scanner scanner;
    InteractionLayer layer;
    GameState previous = GameState::Loading;
public:
    void step(std::string_view record) {
        scanner.Init(record);
        const auto player = scanner.LocatePlayerEntity();
        const auto inventory = scanner.InventoryOffset();
        if (player) std::cout << "[ANALYSIS] Player @ " << *player << '\n';
        if (inventory) std::cout << "[ANALYSIS] Inventory @ " << *inventory << '\n';
        const auto state = !player ? GameState::Loading :
            inventory ? GameState::InventoryOpen : GameState::Playing;
        if (state == GameState::Loading) {
            std::cout << "[MONITORING] Waiting for player data\n";
        } else if (state != previous) {
            if (state == GameState::Playing) layer.ExecuteKeyAction('I');
            else layer.ExecuteAction({120, 80}, "Pickpocket");
        }
        if (state == GameState::InventoryOpen) {
            if (auto weight = scanner.CurrentWeight())
                std::cout << "[ANALYSIS] CurrentWeight = " << *weight << '\n';
            else std::cout << "[ANALYSIS] CurrentWeight unavailable\n";
        }
        previous = state;
    }
};
}

int main(int argc, char** argv) {
    if (argc > 2 || (argc == 2 && std::string_view(argv[1]) != "--stdin")) {
        std::cerr << "Usage: ClientAnalyzer [--stdin]\n";
        return 2;
    }
    std::cout << "[SYSTEM] ClientAnalyzer snapshot replay\n";
    Replay replay;
    if (argc == 1) {
        for (auto record : {"Loading", "Player", "UI|Player|Inventory|CurrentWeight=12.5"})
            replay.step(record);
    } else {
        std::string line;
        while (std::getline(std::cin, line)) {
            if (!line.empty() && line.back() == '\r') line.pop_back();
            replay.step(line);
        }
        if (std::cin.bad() || !std::cin.eof()) {
            std::cerr << "[ERROR] Failed to read snapshot stream\n";
            return 1;
        }
    }
    return 0;
}
