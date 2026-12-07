using System;
using System.Collections.Generic;
using UnityEngine;

namespace Motu.Towns
{
    public sealed partial class TownRenderer
    {
        private SettlementArea[] settlementAreas = Array.Empty<SettlementArea>();
        private readonly List<LocatedBuilding> locatedBuildings = new();

        private sealed class SettlementArea
        {
            internal readonly string Name;
            internal readonly Vector3 Centre;
            private Rect outline;
            private bool populated;

            internal SettlementArea(string name, Vector3 centre)
            {
                Name = name;
                Centre = centre;
            }

            internal void Include(Bounds bounds)
            {
                var corners = Rect.MinMaxRect(bounds.min.x, bounds.min.z, bounds.max.x, bounds.max.z);
                outline = populated ? Rect.MinMaxRect(
                    Mathf.Min(outline.xMin, corners.xMin), Mathf.Min(outline.yMin, corners.yMin),
                    Mathf.Max(outline.xMax, corners.xMax), Mathf.Max(outline.yMax, corners.yMax)) : corners;
                populated = true;
            }

            internal bool Contains(Vector2 point) => populated && outline.Contains(point);
        }

        private readonly struct LocatedBuilding
        {
            internal readonly Transform Frame;
            internal readonly Bounds Shell;
            internal readonly IReadOnlyList<Rect> Slabs;
            internal readonly SettlementArea Settlement;
            internal readonly string Use;

            internal LocatedBuilding(Transform frame, Bounds shell, IReadOnlyList<Rect> slabs,
                SettlementArea settlement, string use)
            {
                Frame = frame;
                Shell = shell;
                Slabs = slabs;
                Settlement = settlement;
                Use = use;
            }

            internal bool Contains(Vector3 position)
            {
                var local = Frame.InverseTransformPoint(position);
                if (local.y < -.03f || local.y >= Shell.max.y) return false;
                var point = new Vector2(local.x, local.z);
                foreach (var slab in Slabs)
                    if (slab.Contains(point)) return true;
                return false;
            }
        }

        private void RecordLocation(Transform frame, TownPrototype source, TownNavigationPrototype navigation,
            Bounds shell, TownDecorationAnchors decorations, int settlementIndex)
        {
            var settlement = settlementIndex >= 0 ? settlementAreas[settlementIndex] : null;
            if (settlement != null)
            {
                var local = transform.worldToLocalMatrix * frame.localToWorldMatrix;
                var bounds = new Bounds(local.MultiplyPoint3x4(shell.center), Vector3.zero);
                for (int x = -1; x <= 1; x += 2)
                    for (int z = -1; z <= 1; z += 2)
                        bounds.Encapsulate(local.MultiplyPoint3x4(shell.center
                            + new Vector3(shell.extents.x * x, 0f, shell.extents.z * z)));
                settlement.Include(bounds);
            }

            if (navigation.GroundSlabs.Count != 0)
                locatedBuildings.Add(new LocatedBuilding(frame, shell, navigation.GroundSlabs, settlement,
                    BuildingUse(source, decorations?.PlacedShopTheme)));
        }

        /// <summary>Find the settlement and building containing a point at an actor's feet.</summary>
        public bool TryDescribeLocation(Vector3 position, out string settlementName, out string buildingUse)
        {
            settlementName = null;
            buildingUse = null;
            foreach (var building in locatedBuildings)
            {
                if (building.Frame == null || !building.Frame.gameObject.activeInHierarchy || !building.Contains(position))
                    continue;
                settlementName = building.Settlement?.Name;
                buildingUse = building.Use;
                return true;
            }

            var local = transform.InverseTransformPoint(position);
            var point = new Vector2(local.x, local.z);
            float best = float.PositiveInfinity;
            foreach (var area in settlementAreas)
            {
                if (area == null || !area.Contains(point)) continue;
                float distance = (point - new Vector2(area.Centre.x, area.Centre.z)).sqrMagnitude;
                if (distance >= best) continue;
                best = distance;
                settlementName = area.Name;
            }
            return settlementName != null;
        }

        private static string BuildingUse(TownPrototype source, string theme)
        {
            if (source.is_church) return "church";
            if (theme != null)
            {
                return theme switch
                {
                    "Pub" => "pub",
                    "Baker" => "bakery",
                    "Blacksmith" => "blacksmith's workshop",
                    "Bookseller" => "bookshop",
                    "Butcher" => "butcher's shop",
                    "Fishmonger" => "fishmonger's shop",
                    "Jeweller" => "jeweller's shop",
                    _ => "shop",
                };
            }

            string id = source.entry_id ?? "";
            if (id.IndexOf("shop", StringComparison.OrdinalIgnoreCase) >= 0)
                return id.IndexOf("workshop", StringComparison.OrdinalIgnoreCase) >= 0 ? "workshop" : "shop";
            if (id.IndexOf("cottage", StringComparison.OrdinalIgnoreCase) >= 0) return "cottage";
            if (id.IndexOf("shack", StringComparison.OrdinalIgnoreCase) >= 0) return "shack";
            if (id.IndexOf("hut", StringComparison.OrdinalIgnoreCase) >= 0) return "hut";
            return "house";
        }
    }
}
