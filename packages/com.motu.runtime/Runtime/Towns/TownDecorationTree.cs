using Motu.Islands;
using UnityEngine;

namespace Motu.Towns
{
    /// <summary>A decoration owns the choice and seeding of its descendants.</summary>
    public interface ISeededDecoration
    {
        void SetSeeds(int rootSeed, int localSeed);
    }

    public static class TownDecorationTree
    {
        /// <summary>Configure a mounted instance, including one still inactive in its pool.</summary>
        public static void Apply(Transform root, int rootSeed, int localSeed)
        {
            if (root.TryGetComponent<ISeededDecoration>(out var decoration)
                && (decoration is not Behaviour behaviour || behaviour.enabled))
            {
                decoration.SetSeeds(rootSeed, localSeed);
                return;
            }

            for (int i = 0; i < root.childCount; i++)
            {
                var child = root.GetChild(i);
                if (child.gameObject.activeSelf)
                    ApplyChild(child, rootSeed, localSeed);
            }
        }

        /// <summary>Seed a selected child, even when it has not been activated yet.</summary>
        public static void ApplyChild(Transform child, int rootSeed, int parentSeed)
        {
            // Address by sibling index so skipping another branch never shifts this seed.
            uint ordinal = (uint)child.GetSiblingIndex() + 1u;
            int localSeed = unchecked((int)IslandRandom.Mix((uint)parentSeed ^ (ordinal * 0x9e3779b9u)));
            Apply(child, rootSeed, localSeed);
        }
    }
}
