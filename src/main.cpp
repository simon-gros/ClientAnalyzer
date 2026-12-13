#include "Actions.h"
#include "Scanner.h"
#include <iostream>

int main() {
    using namespace std::literals;
    ActionLog actions(std::cout);
    for (auto snapshot : {"Loading"sv, "Player"sv, "UI|Player|Inventory"sv}) {
        std::cout << "Snapshot: " << snapshot << '\n';
        GameState state = GameState::Loading;
        for (auto label : {"Player"sv, "Inventory"sv}) {
            const auto offset = scanner::findLabel(snapshot, label);
            if (offset == std::string_view::npos) continue;
            std::cout << label << " @ " << offset << '\n';
            state = label == "Inventory" ? GameState::InventoryOpen : GameState::Playing;
        }
        if (state == GameState::Playing) actions.key('I');
        if (state == GameState::InventoryOpen) actions.click({120, 80});
    }
}
