import os
os.environ['QT_QPA_PLATFORM'] = 'offscreen'
import unittest
from PySide6.QtWidgets import QApplication
from app import Window

class GuiTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls): cls.app=QApplication.instance() or QApplication([])
    def test_window_local_navigation_and_report(self):
        window=Window()
        self.assertEqual(window.pages.count(),4)
        self.assertTrue(window.player.source().isEmpty())
        self.assertEqual(window.status.text(),'Choose local audio or search for music.')
        window.close()

if __name__=='__main__': unittest.main()
