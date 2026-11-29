using System.Reflection;
using Motu.Towns;
using NUnit.Framework;
using UnityEngine;

namespace Motu.Tests
{
    public sealed class TownBuildingDecorationThemeTests
    {
        private TownDecorationCatalogue catalogue;
        private GameObject bakerSign, bookSign, bookDisplay, planter;

        [SetUp]
        public void SetUp()
        {
            catalogue = ScriptableObject.CreateInstance<TownDecorationCatalogue>();
            bakerSign = new GameObject("Baker Sign");
            bookSign = new GameObject("Book Sign");
            bookDisplay = new GameObject("Books");
            planter = new GameObject("Planter");
            SetField("entries", new[]
            {
                new TownDecorationBinding
                {
                    label = "wall.sign", prefabs = new[] { bakerSign, null, bookSign },
                    facingAxis = TownDecorationAxis.PositiveZ, forwardAxis = TownDecorationAxis.PositiveY,
                    axisOverrides = new[] { new TownDecorationPrefabAxes { prefab = bookSign, facingAxis = TownDecorationAxis.NegativeZ } }
                },
                new TownDecorationBinding { label = "floor.shop-display", prefabs = new[] { bookDisplay } },
                new TownDecorationBinding { label = "wall.planter", prefabs = new[] { planter } },
            });
        }

        [TearDown]
        public void TearDown()
        {
            Object.DestroyImmediate(catalogue);
            Object.DestroyImmediate(bakerSign);
            Object.DestroyImmediate(bookSign);
            Object.DestroyImmediate(bookDisplay);
            Object.DestroyImmediate(planter);
        }

        [Test]
        public void CatalogueWithoutThemesPreservesFlatSelectionAndNullSlots()
        {
            var theme = catalogue.SelectBuildingTheme(42);
            Assert.That(theme, Is.Null);
            Assert.That(catalogue.CountPrefabs("wall.sign"), Is.EqualTo(2));
            Assert.That(catalogue.SelectPrefab("wall.sign", 2, theme).prefab, Is.SameAs(bakerSign));
            Assert.That(catalogue.SelectPrefab("wall.sign", 3, theme).prefab, Is.SameAs(bookSign));
        }

        [Test]
        public void ThemeFiltersVariantsAndUsesTheCatalogueMountingAxes()
        {
            var baker = new TownDecorationTheme { name = "Baker", bindings = new[] { Binding("wall.sign", bakerSign) } };
            var bookseller = new TownDecorationTheme
            {
                name = "Bookseller", bindings = new[] { Binding("wall.sign", bookSign), Binding("floor.shop-display", bookDisplay) }
            };
            SetField("buildingThemes", new[] { baker, bookseller });

            var selected = catalogue.SelectPrefab("wall.sign", 0, bookseller);
            Assert.That(selected.prefab, Is.SameAs(bookSign));
            var overrideRotation = TownDecorationPrefabAxes.RotationOffset(TownDecorationAxis.NegativeZ, TownDecorationAxis.PositiveY);
            Assert.That(Quaternion.Angle(selected.rotationOffset, overrideRotation), Is.LessThan(0.01f));
            Assert.That(catalogue.SelectPrefab("floor.shop-display", 9, bookseller).prefab, Is.SameAs(bookDisplay));
            Assert.That(catalogue.SelectPrefab("wall.sign", 1).prefab, Is.SameAs(bookSign));

            Assert.That(catalogue.SelectPrefab("floor.shop-display", 0, baker).prefab, Is.Null);
            Assert.That(catalogue.SelectPrefab("wall.planter", 42, baker).prefab, Is.SameAs(planter));
            baker.bindings = new[] { Binding("wall.sign", null) };
            Assert.That(catalogue.SelectPrefab("wall.sign", 0, baker).prefab, Is.Null);
        }

        private static TownDecorationThemeBinding Binding(string label, GameObject prefab) =>
            new() { label = label, prefabs = new[] { prefab } };

        private void SetField(string name, object value) =>
            typeof(TownDecorationCatalogue).GetField(name, BindingFlags.Instance | BindingFlags.NonPublic).SetValue(catalogue, value);
    }
}
