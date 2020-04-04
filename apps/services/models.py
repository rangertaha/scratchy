from datetime import datetime

from django.db import models


TASK_CHOICES = [
    ('People Search', (
        ('search.zabasearch', 'zabasearch.com'),
    )),
    ('Data Brokers', (
        ('--', '--'),
        ('--', '--'),
    )),
    ('Credit & Insurance Solicitations', (
        ('--', '--'),
    )),
    ('Junk Mailers', (
        ('--', '--'),
    )),
    ('Telemarketing', (
        ('--', '--'),
    )),
]


class Service(models.Model):
    type = models.ManyToManyField('online.Category', blank=True)
    name = models.CharField(max_length=130)
    description = models.CharField(max_length=250, blank=True)
    url = models.URLField(max_length=250)

    # Details
    task = models.CharField(choices=TASK_CHOICES, max_length=120)
    fields = models.CharField(max_length=512)
    schedule = models.CharField(max_length=20, default='0 0 1 * *')

    # Metadata
    created = models.DateTimeField(auto_now_add=True)
    updated = models.DateTimeField(auto_now=True)
    deleted = models.BooleanField(default=False)
    valid = models.BooleanField(default=True)

    def __str__(self):
        return self.name

