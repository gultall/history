"""Validate the legal setup used by the installed Summit Stacks observer."""
from random import Random
import unittest

from qualify_m36b import summit_plan


class SummitSetup(unittest.TestCase):
    def test_exposes_a_pair_in_a_deal_without_an_opening_transfer(self):
        deck = list(range(52))
        Random(1).shuffle(deck)
        stacks = [tuple(deck[i::8]) for i in range(8)]
        plan = summit_plan(tuple(stacks))
        self.assertGreater(len(plan), 1)
        self.assertTrue(any(8 <= dest < 12 for _, _, dest in plan[:-1]))
        parked = set()

        def fits(card, parent):
            card_rank, card_suit = divmod(card, 4)
            parent_rank, parent_suit = divmod(parent, 4)
            return card_rank + 1 == parent_rank and card_suit // 2 != parent_suit // 2

        for step, (source, row, dest) in enumerate(plan):
            cards = stacks[source][row:]
            self.assertEqual(len(cards), 2 if step == len(plan) - 1 else 1)
            self.assertNotEqual(source, dest)
            if dest < 8:
                target = stacks[dest]
                self.assertTrue(not target or fits(cards[0], target[-1]))
                self.assertTrue(all(fits(upper, lower) for lower, upper in zip(cards, cards[1:])))
                capacity = (5 - len(parked)) << sum(not col for i, col in enumerate(stacks) if i != dest)
                self.assertLessEqual(len(cards), capacity)
                stacks[dest] += cards
            else:
                self.assertIn(dest, range(8, 12))
                self.assertNotIn(dest, parked)
                parked.add(dest)
            stacks[source] = stacks[source][:row]
