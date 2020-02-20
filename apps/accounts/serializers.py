from rest_framework import serializers

from .models import Profile, Subscription


class ProfileSerializer(serializers.HyperlinkedModelSerializer):
    class Meta:
        model = Profile
        fields = ['id', 'user', 'created', 'updated', 'deleted']


class SubscriptionSerializer(serializers.HyperlinkedModelSerializer):
    class Meta:
        model = Subscription
        fields = ['id', 'profile', 'name', 'created', 'updated', 'deleted']
