using Motu.Towns;
using UnityEngine;

namespace Motu.Tests
{
    [ExecuteAlways, AddComponentMenu("")]
    public sealed class TownDecorationSeedProbe : MonoBehaviour, ISeededDecoration
    {
        public (int root, int local) Seeds { get; private set; }
        public int SeedCount { get; private set; }
        public int EnableCount { get; private set; }
        public int SeedCountAtEnable { get; private set; }
        public bool SeededWhileActive { get; private set; }

        public void SetSeeds(int rootSeed, int localSeed)
        {
            Seeds = (rootSeed, localSeed);
            SeedCount++;
            SeededWhileActive |= gameObject.activeInHierarchy;
        }

        private void OnEnable()
        {
            EnableCount++;
            SeedCountAtEnable = SeedCount;
        }
    }
}
