from __future__ import print_function, unicode_literals

from django.core.management.base import BaseCommand


class Command(BaseCommand):

    help = "Example command"

    def handle(self, *args, **options):
        print("TESTING")
