# Create your tasks here
from __future__ import absolute_import, unicode_literals
from celery import shared_task

from .models import Person
from .sources.search.zabasearch import retrieve


@shared_task
def zabasearch(person):
    results = retrieve(hidden=False)

    for result in results:
        p = Person.objects.get_or_create()
    return results

