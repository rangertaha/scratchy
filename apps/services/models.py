from django.db import models

TASK_TYPES_CHOICES = [
    ('people.search', 'People Search'),
    ('databrokers', 'Data Brokers'),
    ('creditcards', 'Credit & Insurance Solicitations'),
    ('junkmail', 'Junk Mailers'),
    ('telemarketing', 'Telemarketing'),
]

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
    name = models.CharField(max_length=130)
    description = models.CharField(max_length=250, blank=True)
    url = models.URLField(max_length=250)

    # Details
    type = models.CharField(choices=TASK_TYPES_CHOICES, max_length=60)
    task = models.CharField(choices=TASK_CHOICES, max_length=120)
    fields = models.CharField(max_length=512)

    # Metadata
    created = models.DateTimeField(auto_now_add=True)
    updated = models.DateTimeField(auto_now=True)
    deleted = models.BooleanField(default=False)
    valid = models.BooleanField(default=True)

    def __str__(self):
        return self.name
