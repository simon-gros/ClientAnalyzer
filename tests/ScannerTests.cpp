#include "Scanner.h"

int main() {
    Scanner s;
    if (!s.Init("Inventory|Player=Alex|CurrentWeight=0") ||
        s.InventoryOffset() != 0 || s.LocatePlayerEntity() != 10 || s.CurrentWeight() != 0.f) return 1;
    s.Init("CurrentWeight=12.5|Player|Player");
    if (s.DetectInventoryStructure() || s.LocatePlayerEntity() != 19 || s.CurrentWeight() != 12.5f) return 2;
    if (s.Init("") || s.LocatePlayerEntity() || s.CurrentWeight()) return 3;
    for (auto bad : {"PlayerTwo|NotInventory|CurrentWeight=2kg", "CurrentWeight=nan", "CurrentWeight="}) {
        s.Init(bad);
        if (s.CurrentWeight() || s.LocatePlayerEntity() || s.DetectInventoryStructure()) return 4;
    }
}
